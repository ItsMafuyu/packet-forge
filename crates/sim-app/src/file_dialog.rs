use crate::theme;
use egui::{Align2, Color32, CornerRadius, FontId, Key, Pos2, Rect, RichText, Sense, Stroke, Vec2};
use sim_core::TopologyFile;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileDialogMode {
    SaveAs,
    Load,
}

#[derive(Debug, Clone)]
pub enum FileDialogAction {
    None,
    ConfirmSave(PathBuf),
    ConfirmLoad(PathBuf),
    Cancelled,
}

#[derive(Debug, Clone)]
struct DirEntryInfo {
    name: String,
    path: PathBuf,
    is_dir: bool,
    size_bytes: u64,
    modified_secs: u64,
}

#[derive(Debug, Clone)]
enum JsonPreview {
    Valid {
        racks: usize,
        devices: usize,
        links: usize,
        power_links: usize,
    },
    Invalid(String),
}

/// Custom Packet Forge dark-themed in-app Save As / Load file browser window.
pub struct FileBrowserDialog {
    pub open: bool,
    pub mode: FileDialogMode,
    pub current_dir: PathBuf,
    path_input: String,
    filename_input: String,
    search_filter: String,
    json_only: bool,
    entries: Vec<DirEntryInfo>,
    selected_file: Option<PathBuf>,
    selected_preview: Option<(PathBuf, JsonPreview)>,
    error_msg: Option<String>,
    creating_folder: bool,
    new_folder_name: String,
    confirm_overwrite_for: Option<PathBuf>,
    focus_filename_once: bool,
}

impl Default for FileBrowserDialog {
    fn default() -> Self {
        let dir = default_packet_forge_dir();
        let path_input = dir.display().to_string();
        Self {
            open: false,
            mode: FileDialogMode::Load,
            current_dir: dir,
            path_input,
            filename_input: "topology.json".into(),
            search_filter: String::new(),
            json_only: true,
            entries: Vec::new(),
            selected_file: None,
            selected_preview: None,
            error_msg: None,
            creating_folder: false,
            new_folder_name: String::new(),
            confirm_overwrite_for: None,
            focus_filename_once: false,
        }
    }
}

/// Dedicated default save folder: `~/Downloads/Data/Packet Forge` (created automatically if missing).
pub fn default_packet_forge_dir() -> PathBuf {
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        let dedicated = home.join("Downloads").join("Data").join("Packet Forge");
        if dedicated.is_dir() || fs::create_dir_all(&dedicated).is_ok() {
            return dedicated;
        }
        let downloads = home.join("Downloads");
        if downloads.is_dir() {
            return downloads;
        }
        if home.is_dir() {
            return home;
        }
    }
    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

impl FileBrowserDialog {
    pub fn open_save_as(&mut self, start_dir: Option<&Path>, default_filename: &str) {
        self.mode = FileDialogMode::SaveAs;
        self.open = true;
        self.error_msg = None;
        self.creating_folder = false;
        self.new_folder_name.clear();
        self.confirm_overwrite_for = None;
        self.search_filter.clear();
        self.filename_input = if default_filename.trim().is_empty() {
            "topology.json".into()
        } else {
            default_filename.to_string()
        };
        self.focus_filename_once = true;

        let dir = start_dir
            .filter(|p| p.is_dir())
            .map(Path::to_path_buf)
            .unwrap_or_else(default_packet_forge_dir);
        self.navigate_to(dir);
    }

    pub fn open_load(&mut self, start_dir: Option<&Path>) {
        self.mode = FileDialogMode::Load;
        self.open = true;
        self.error_msg = None;
        self.creating_folder = false;
        self.new_folder_name.clear();
        self.confirm_overwrite_for = None;
        self.search_filter.clear();
        self.filename_input.clear();
        self.focus_filename_once = false;

        let dir = start_dir
            .filter(|p| p.is_dir())
            .map(Path::to_path_buf)
            .unwrap_or_else(default_packet_forge_dir);
        self.navigate_to(dir);
    }

    pub fn close(&mut self) {
        self.open = false;
        self.creating_folder = false;
        self.confirm_overwrite_for = None;
        self.error_msg = None;
    }

    fn navigate_to(&mut self, dir: PathBuf) {
        if dir.is_dir() {
            self.current_dir = dir;
            self.path_input = self.current_dir.display().to_string();
            self.selected_file = None;
            self.selected_preview = None;
            self.confirm_overwrite_for = None;
            self.error_msg = None;
            self.refresh_entries();
        } else {
            self.error_msg = Some(format!("Folder not found: {}", dir.display()));
        }
    }

    fn refresh_entries(&mut self) {
        self.entries.clear();
        match fs::read_dir(&self.current_dir) {
            Ok(read_dir) => {
                for entry in read_dir.flatten() {
                    let path = entry.path();
                    let Some(name) = entry.file_name().to_str().map(str::to_string) else {
                        continue;
                    };
                    let meta = entry.metadata().ok();
                    let is_dir = meta.as_ref().is_some_and(|m| m.is_dir());
                    let size_bytes = meta.as_ref().map(|m| m.len()).unwrap_or(0);
                    let modified_secs = meta
                        .as_ref()
                        .and_then(|m| m.modified().ok())
                        .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
                        .map(|d| d.as_secs())
                        .unwrap_or(0);
                    self.entries.push(DirEntryInfo {
                        name,
                        path,
                        is_dir,
                        size_bytes,
                        modified_secs,
                    });
                }
                self.entries.sort_by(|a, b| {
                    b.is_dir
                        .cmp(&a.is_dir)
                        .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()))
                });
            }
            Err(e) => {
                self.error_msg = Some(format!("Unable to read directory: {e}"));
            }
        }
    }

    fn select_file(&mut self, path: PathBuf) {
        if let Some(fname) = path.file_name().and_then(|n| n.to_str()) {
            self.filename_input = fname.to_string();
        }
        self.confirm_overwrite_for = None;
        self.error_msg = None;

        // Parse a lightweight topology preview for .json files
        let preview = if path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("json"))
        {
            match fs::read_to_string(&path) {
                Ok(content) => {
                    let cleaned = content.trim_start_matches('\u{feff}').trim();
                    match serde_json::from_str::<TopologyFile>(cleaned) {
                        Ok(topo) => Some(JsonPreview::Valid {
                            racks: topo.racks.len(),
                            devices: topo.devices.len(),
                            links: topo.links.len(),
                            power_links: topo.power_links.len(),
                        }),
                        Err(_) => Some(JsonPreview::Invalid(
                            "Not a Packet Forge topology file".into(),
                        )),
                    }
                }
                Err(e) => Some(JsonPreview::Invalid(format!("Unreadable: {e}"))),
            }
        } else {
            None
        };

        self.selected_preview = preview.map(|p| (path.clone(), p));
        self.selected_file = Some(path);
    }

    fn resolve_save_target(&self) -> Result<PathBuf, String> {
        let trimmed = self.filename_input.trim();
        if trimmed.is_empty() {
            return Err("Enter a file name to save".into());
        }
        if trimmed.contains('\0') || trimmed.chars().any(char::is_control) {
            return Err("File name contains invalid control characters".into());
        }
        if trimmed.ends_with('/') || trimmed.ends_with('\\') {
            return Err("Enter a file name, not a folder path".into());
        }
        if trimmed == "."
            || trimmed == ".."
            || trimmed.ends_with("/.")
            || trimmed.ends_with("/..")
            || trimmed.ends_with("\\.")
            || trimmed.ends_with("\\..")
        {
            return Err("File name cannot be '.' or '..'".into());
        }
        let mut target = if Path::new(trimmed).is_absolute() {
            PathBuf::from(trimmed)
        } else {
            self.current_dir.join(trimmed)
        };
        let fname = target
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| "Enter a valid file name".to_string())?;
        if fname == "."
            || fname == ".."
            || fname.trim_start_matches('.').is_empty()
            || fname.eq_ignore_ascii_case(".json")
        {
            return Err("Enter a valid file name".into());
        }
        if target.extension().is_none() {
            target.set_extension("json");
        }
        let Some(parent) = target.parent() else {
            return Err("Invalid target folder".into());
        };
        if !parent.is_dir() {
            return Err(format!("Destination folder not found: {}", parent.display()));
        }
        if target.is_dir() {
            return Err("Cannot overwrite a folder with a file".into());
        }
        Ok(target)
    }

    fn validate_load_target(&mut self, path: &Path) -> bool {
        if path.is_file() {
            true
        } else {
            self.error_msg = Some(format!("File not found: {}", path.display()));
            self.selected_file = None;
            self.selected_preview = None;
            self.refresh_entries();
            false
        }
    }

    /// Render the floating Packet Forge Save As / Load dialog window.
    pub fn show(&mut self, ctx: &egui::Context) -> FileDialogAction {
        if !self.open {
            return FileDialogAction::None;
        }

        let mut action = FileDialogAction::None;
        let mut keep_open = self.open;

        // Escape cancels unless currently editing New Folder name
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            if self.creating_folder {
                self.creating_folder = false;
                self.new_folder_name.clear();
            } else {
                self.close();
                return FileDialogAction::Cancelled;
            }
        }

        let title = match self.mode {
            FileDialogMode::SaveAs => "Save Topology As — Packet Forge",
            FileDialogMode::Load => "Load Topology — Packet Forge",
        };
        let default_size = Vec2::new(660.0, 380.0);
        let screen = ctx.screen_rect();
        let default_pos = Pos2::new(
            (screen.center().x - default_size.x * 0.5).max(screen.left() + 20.0),
            (screen.center().y - (default_size.y + 90.0) * 0.5).max(screen.top() + 52.0),
        );

        let window_frame = egui::Frame::window(&ctx.style())
            .fill(theme::BG_PANEL)
            .stroke(Stroke::new(1.5_f32, theme::ACCENT_CYAN))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(egui::Margin::same(12));

        egui::Window::new(
            RichText::new(title)
                .strong()
                .color(theme::ACCENT_CYAN),
        )
        .id(egui::Id::new("packet_forge_file_dialog"))
        .open(&mut keep_open)
        .movable(true)
        .collapsible(false)
        .resizable(true)
        .constrain(true)
        .default_pos(default_pos)
        .default_size(default_size)
        .min_width(520.0)
        .min_height(300.0)
        .max_size((screen.size() - Vec2::splat(32.0)).max(default_size))
        .frame(window_frame)
        .show(ctx, |ui| {
            // 1. Top Navigation & Path Bar
            egui::TopBottomPanel::top("pf_file_dialog_top")
                .frame(egui::Frame::NONE)
                .show_separator_line(false)
                .show_inside(ui, |ui| {
                    ui.horizontal(|ui| {
                        let can_up = self.current_dir.parent().is_some();
                        if ui
                            .add_enabled(can_up, egui::Button::new("^ Up"))
                            .on_hover_text("Go to parent folder")
                            .clicked()
                        {
                            if let Some(parent) = self.current_dir.parent().map(Path::to_path_buf) {
                                self.navigate_to(parent);
                            }
                        }
                        if ui
                            .button("Refresh")
                            .on_hover_text("Refresh folder contents")
                            .clicked()
                        {
                            self.refresh_entries();
                        }
                        if self.mode == FileDialogMode::SaveAs {
                            if ui
                                .selectable_label(self.creating_folder, "+ Folder")
                                .on_hover_text("Create a new subfolder here")
                                .clicked()
                            {
                                self.creating_folder = !self.creating_folder;
                                self.new_folder_name.clear();
                            }
                        }

                        let path_w = (ui.available_width() - 2.0).max(100.0);
                        let path_resp = ui.add(
                            egui::TextEdit::singleline(&mut self.path_input)
                                .desired_width(path_w)
                                .font(egui::TextStyle::Monospace)
                                .hint_text(
                                    RichText::new("/path/to/folder")
                                        .color(theme::TEXT_PLACEHOLDER),
                                ),
                        );
                        if path_resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                            let target = PathBuf::from(self.path_input.trim());
                            if target.is_file() && self.mode == FileDialogMode::Load {
                                if let Some(parent) = target.parent().map(Path::to_path_buf) {
                                    self.navigate_to(parent);
                                }
                                self.select_file(target);
                            } else {
                                self.navigate_to(target);
                            }
                        }
                    });

                    // Optional inline New Folder bar
                    if self.creating_folder {
                        ui.add_space(4.0);
                        egui::Frame::new()
                            .fill(theme::BG_CARD)
                            .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
                            .corner_radius(CornerRadius::same(6))
                            .inner_margin(egui::Margin::symmetric(8, 5))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new("New Folder:")
                                            .size(11.5)
                                            .color(theme::TEXT_SECONDARY),
                                    );
                                    let resp = ui.add(
                                        egui::TextEdit::singleline(&mut self.new_folder_name)
                                            .desired_width(220.0)
                                            .hint_text(
                                                RichText::new("e.g. Homelab")
                                                    .color(theme::TEXT_PLACEHOLDER),
                                            ),
                                    );
                                    let create_now = ui.button("Create").clicked()
                                        || (resp.lost_focus()
                                            && ui.input(|i| i.key_pressed(Key::Enter)));
                                    if create_now {
                                        let name = self.new_folder_name.trim();
                                        if name.is_empty() {
                                            self.error_msg =
                                                Some("Enter a folder name".to_string());
                                        } else if name == "."
                                            || name == ".."
                                            || name.contains('/')
                                            || name.contains('\\')
                                            || name.contains('\0')
                                            || name.chars().any(char::is_control)
                                        {
                                            self.error_msg = Some(
                                                "Invalid folder name (avoid '/', '\\', '.' or '..')"
                                                    .to_string(),
                                            );
                                        } else {
                                            let new_dir = self.current_dir.join(name);
                                            match fs::create_dir_all(&new_dir) {
                                                Ok(()) => {
                                                    self.creating_folder = false;
                                                    self.new_folder_name.clear();
                                                    self.navigate_to(new_dir);
                                                }
                                                Err(e) => {
                                                    self.error_msg = Some(format!(
                                                        "Could not create folder: {e}"
                                                    ));
                                                }
                                            }
                                        }
                                    }
                                    if ui.button("Cancel").clicked() {
                                        self.creating_folder = false;
                                        self.new_folder_name.clear();
                                    }
                                });
                            });
                    }
                    ui.add_space(6.0);
                });

            // 2. Bottom Status, Overwrite Confirmation & Action Bar (claimed BEFORE body so body fills exact remaining height)
            egui::TopBottomPanel::bottom("pf_file_dialog_bottom")
                .frame(egui::Frame::NONE)
                .show_separator_line(false)
                .show_inside(ui, |ui| {
                    ui.add_space(6.0);

                    // Topology Preview / Error / Current Folder
                    if let Some(err) = &self.error_msg {
                        ui.add(
                            egui::Label::new(
                                RichText::new(err).size(11.0).color(theme::ACCENT_RED),
                            )
                            .truncate(),
                        );
                    } else if let Some((_, preview)) = &self.selected_preview {
                        match preview {
                            JsonPreview::Valid {
                                racks,
                                devices,
                                links,
                                power_links,
                            } => {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(format!(
                                            "Topology preview: {racks} rack(s) • {devices} device(s) • {links} cable(s) • {power_links} power cord(s)"
                                        ))
                                        .monospace()
                                        .size(10.8)
                                        .color(theme::ACCENT_EMERALD),
                                    )
                                    .truncate(),
                                );
                            }
                            JsonPreview::Invalid(msg) => {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(format!("Warning: {msg}"))
                                            .size(10.8)
                                            .color(theme::ACCENT_AMBER),
                                    )
                                    .truncate(),
                                );
                            }
                        }
                    } else {
                        ui.add(
                            egui::Label::new(
                                RichText::new(format!("Folder: {}", self.current_dir.display()))
                                    .monospace()
                                    .size(10.2)
                                    .color(theme::TEXT_MUTED),
                            )
                            .truncate(),
                        );
                    }

                    if let Some(overwrite_path) = self.confirm_overwrite_for.clone() {
                        ui.add_space(4.0);
                        egui::Frame::new()
                            .fill(Color32::from_rgba_unmultiplied(245, 158, 11, 24))
                            .stroke(Stroke::new(1.0_f32, theme::ACCENT_AMBER))
                            .corner_radius(CornerRadius::same(6))
                            .inner_margin(egui::Margin::symmetric(8, 5))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if ui
                                                .button(
                                                    RichText::new("Overwrite")
                                                        .strong()
                                                        .color(theme::ACCENT_AMBER),
                                                )
                                                .clicked()
                                            {
                                                action = FileDialogAction::ConfirmSave(
                                                    overwrite_path.clone(),
                                                );
                                            }
                                            if ui.button("Cancel").clicked() {
                                                self.confirm_overwrite_for = None;
                                            }
                                            ui.with_layout(
                                                egui::Layout::left_to_right(egui::Align::Center),
                                                |ui| {
                                                    let fname = overwrite_path
                                                        .file_name()
                                                        .and_then(|n| n.to_str())
                                                        .unwrap_or("file.json");
                                                    ui.add(
                                                        egui::Label::new(
                                                            RichText::new(format!(
                                                                "'{fname}' already exists. Overwrite it?"
                                                            ))
                                                            .size(11.5)
                                                            .color(theme::ACCENT_AMBER),
                                                        )
                                                        .truncate(),
                                                    );
                                                },
                                            );
                                        },
                                    );
                                });
                            });
                    }

                    ui.add_space(4.0);
                    ui.separator();
                    ui.add_space(4.0);

                    // Action Bar
                    match self.mode {
                        FileDialogMode::SaveAs => {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new("File name:")
                                        .size(11.5)
                                        .color(theme::TEXT_SECONDARY),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        let save_clicked = ui
                                            .button(
                                                RichText::new("Save")
                                                    .strong()
                                                    .color(theme::ACCENT_CYAN),
                                            )
                                            .clicked();
                                        if ui.button("Cancel").clicked() {
                                            action = FileDialogAction::Cancelled;
                                        }
                                        let input_w = (ui.available_width() - 4.0).max(100.0);
                                        let resp = ui.add(
                                            egui::TextEdit::singleline(&mut self.filename_input)
                                                .desired_width(input_w)
                                                .font(egui::TextStyle::Monospace)
                                                .hint_text(
                                                    RichText::new("my-network.json")
                                                        .color(theme::TEXT_PLACEHOLDER),
                                                ),
                                        );
                                        if self.focus_filename_once {
                                            resp.request_focus();
                                            self.focus_filename_once = false;
                                        }
                                        if resp.changed() {
                                            self.confirm_overwrite_for = None;
                                            self.error_msg = None;
                                        }
                                        let submitted_enter = resp.lost_focus()
                                            && ui.input(|i| i.key_pressed(Key::Enter));

                                        if save_clicked || submitted_enter {
                                            match self.resolve_save_target() {
                                                Ok(path) => {
                                                    if path.exists() {
                                                        self.confirm_overwrite_for = Some(path);
                                                    } else {
                                                        action =
                                                            FileDialogAction::ConfirmSave(path);
                                                    }
                                                }
                                                Err(e) => self.error_msg = Some(e),
                                            }
                                        }
                                    },
                                );
                            });
                        }
                        FileDialogMode::Load => {
                            let enter_load = self.selected_file.is_some()
                                && !ctx.wants_keyboard_input()
                                && ui.input(|i| i.key_pressed(Key::Enter));

                            ui.horizontal(|ui| {
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        let can_load = self.selected_file.is_some();
                                        let load_clicked = ui
                                            .add_enabled(
                                                can_load,
                                                egui::Button::new(
                                                    RichText::new("Load").strong().color(
                                                        if can_load {
                                                            theme::ACCENT_EMERALD
                                                        } else {
                                                            theme::TEXT_MUTED
                                                        },
                                                    ),
                                                ),
                                            )
                                            .clicked();
                                        if load_clicked || enter_load {
                                            if let Some(path) = self.selected_file.clone() {
                                                if self.validate_load_target(&path) {
                                                    action = FileDialogAction::ConfirmLoad(path);
                                                }
                                            }
                                        }
                                        if ui.button("Cancel").clicked() {
                                            action = FileDialogAction::Cancelled;
                                        }
                                        ui.with_layout(
                                            egui::Layout::left_to_right(egui::Align::Center),
                                            |ui| {
                                                let selected_label = self
                                                    .selected_file
                                                    .as_deref()
                                                    .and_then(|p| p.file_name())
                                                    .and_then(|n| n.to_str())
                                                    .unwrap_or("Select a .json topology file...");
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(selected_label)
                                                            .monospace()
                                                            .size(11.5)
                                                            .color(
                                                                if self.selected_file.is_some() {
                                                                    theme::TEXT_PRIMARY
                                                                } else {
                                                                    theme::TEXT_MUTED
                                                                },
                                                            ),
                                                    )
                                                    .truncate(),
                                                );
                                            },
                                        );
                                    },
                                );
                            });
                        }
                    }
                });

            // 3. Left Quick-Places Sidebar (fixed width, exact panel height)
            egui::SidePanel::left("pf_file_dialog_places")
                .resizable(false)
                .exact_width(156.0)
                .show_separator_line(false)
                .frame(
                    egui::Frame::new()
                        .fill(theme::BG_INPUT)
                        .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
                        .corner_radius(CornerRadius::same(7))
                        .inner_margin(egui::Margin::same(7)),
                )
                .show_inside(ui, |ui| {
                    ui.label(
                        RichText::new("PLACES")
                            .size(10.0)
                            .strong()
                            .color(theme::TEXT_MUTED),
                    );
                    ui.add_space(6.0);

                    let pf_dir = default_packet_forge_dir();
                    let places = build_quick_places(&pf_dir);
                    let mut nav_target: Option<PathBuf> = None;
                    let btn_w = ui.available_width();
                    for (label, path, is_primary) in places {
                        let is_active = self.current_dir == path;
                        let txt_col = if is_active {
                            Color32::WHITE
                        } else if is_primary {
                            theme::ACCENT_CYAN
                        } else {
                            theme::TEXT_SECONDARY
                        };
                        let btn = ui.add_sized(
                            [btn_w, 26.0],
                            egui::Button::new(
                                RichText::new(label)
                                    .size(11.5)
                                    .strong()
                                    .color(txt_col),
                            )
                            .fill(if is_active {
                                Color32::from_rgba_unmultiplied(56, 189, 248, 45)
                            } else {
                                Color32::TRANSPARENT
                            })
                            .stroke(if is_active {
                                Stroke::new(1.0_f32, theme::ACCENT_CYAN)
                            } else {
                                Stroke::NONE
                            }),
                        );
                        if btn.on_hover_text(path.display().to_string()).clicked() {
                            nav_target = Some(path);
                        }
                        ui.add_space(2.0);
                    }
                    if let Some(target) = nav_target {
                        self.navigate_to(target);
                    }
                });

            // 4. Central File Listing (fills exact remaining width & height without expanding window)
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE.inner_margin(egui::Margin {
                    left: 8,
                    right: 0,
                    top: 0,
                    bottom: 0,
                }))
                .show_inside(ui, |ui| {
                    // Search + *.json filter bar
                    ui.horizontal(|ui| {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.checkbox(&mut self.json_only, "*.json only");
                            let search_w = (ui.available_width() - 4.0).max(80.0);
                            ui.add(
                                egui::TextEdit::singleline(&mut self.search_filter)
                                    .desired_width(search_w)
                                    .hint_text(
                                        RichText::new("Filter files...")
                                            .color(theme::TEXT_PLACEHOLDER),
                                    ),
                            );
                        });
                    });

                    ui.add_space(5.0);

                    // Scrollable directory & file rows
                    egui::Frame::new()
                        .fill(theme::BG_INPUT)
                        .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
                        .corner_radius(CornerRadius::same(7))
                        .inner_margin(egui::Margin::same(5))
                        .show(ui, |ui| {
                            let search_lower = self.search_filter.trim().to_ascii_lowercase();
                            let visible: Vec<DirEntryInfo> = self
                                .entries
                                .iter()
                                .filter(|e| {
                                    // Hide dotfiles unless explicitly searching for them
                                    if e.name.starts_with('.') && !search_lower.starts_with('.') {
                                        return false;
                                    }
                                    if !e.is_dir && self.json_only {
                                        let is_json = e
                                            .path
                                            .extension()
                                            .and_then(|ext| ext.to_str())
                                            .is_some_and(|ext| ext.eq_ignore_ascii_case("json"));
                                        if !is_json {
                                            return false;
                                        }
                                    }
                                    if !search_lower.is_empty()
                                        && !e.name.to_ascii_lowercase().contains(&search_lower)
                                    {
                                        return false;
                                    }
                                    true
                                })
                                .cloned()
                                .collect();

                            let mut open_dir: Option<PathBuf> = None;
                            let mut select_path: Option<PathBuf> = None;
                            let mut double_clicked_file: Option<PathBuf> = None;

                            egui::ScrollArea::vertical()
                                .id_salt("file_browser_scroll")
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    if visible.is_empty() {
                                        ui.add_space(28.0);
                                        ui.centered_and_justified(|ui| {
                                            ui.label(
                                                RichText::new(if self.json_only {
                                                    "No .json topologies in this folder yet"
                                                } else {
                                                    "Empty folder"
                                                })
                                                .size(12.0)
                                                .color(theme::TEXT_MUTED),
                                            );
                                        });
                                    } else {
                                        for entry in &visible {
                                            let is_selected = self
                                                .selected_file
                                                .as_ref()
                                                .is_some_and(|p| p == &entry.path);
                                            let row_resp = draw_file_row(ui, entry, is_selected);
                                            if entry.is_dir {
                                                if row_resp.clicked() {
                                                    open_dir = Some(entry.path.clone());
                                                }
                                            } else if row_resp.double_clicked() {
                                                select_path = Some(entry.path.clone());
                                                double_clicked_file = Some(entry.path.clone());
                                            } else if row_resp.clicked() {
                                                select_path = Some(entry.path.clone());
                                            }
                                        }
                                    }
                                });

                            if let Some(dir) = open_dir {
                                self.navigate_to(dir);
                            }
                            if let Some(path) = select_path {
                                self.select_file(path);
                            }
                            if let Some(path) = double_clicked_file {
                                match self.mode {
                                    FileDialogMode::Load => {
                                        if self.validate_load_target(&path) {
                                            action = FileDialogAction::ConfirmLoad(path);
                                        }
                                    }
                                    FileDialogMode::SaveAs => {
                                        if path.is_dir() {
                                            self.error_msg = Some(
                                                "Cannot overwrite a folder with a file".into(),
                                            );
                                        } else if path.exists() {
                                            self.confirm_overwrite_for = Some(path);
                                        } else {
                                            action = FileDialogAction::ConfirmSave(path);
                                        }
                                    }
                                }
                            }
                        });
                });
        });

        if !keep_open {
            self.close();
            if matches!(action, FileDialogAction::None) {
                return FileDialogAction::Cancelled;
            }
        }
        if !matches!(action, FileDialogAction::None) {
            self.close();
        }
        action
    }
}

fn build_quick_places(pf_dir: &Path) -> Vec<(&'static str, PathBuf, bool)> {
    let mut list = Vec::new();
    list.push(("Packet Forge", pf_dir.to_path_buf(), true));
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        let dl = home.join("Downloads");
        if dl.is_dir() {
            list.push(("Downloads", dl, false));
        }
        let docs = home.join("Documents");
        if docs.is_dir() {
            list.push(("Documents", docs, false));
        }
        let desk = home.join("Desktop");
        if desk.is_dir() {
            list.push(("Desktop", desk, false));
        }
        if home.is_dir() {
            list.push(("Home", home, false));
        }
    }
    list
}

fn draw_file_row(ui: &mut egui::Ui, entry: &DirEntryInfo, is_selected: bool) -> egui::Response {
    let desired = Vec2::new(ui.available_width(), 26.0);
    let (rect, resp) = ui.allocate_exact_size(desired, Sense::click());

    let fill = if is_selected {
        Color32::from_rgba_unmultiplied(56, 189, 248, 42)
    } else if resp.hovered() {
        theme::BG_CARD_HOVER
    } else {
        Color32::TRANSPARENT
    };
    if fill != Color32::TRANSPARENT {
        ui.painter().rect_filled(rect, CornerRadius::same(5), fill);
    }
    if is_selected {
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(5),
            Stroke::new(1.0_f32, theme::ACCENT_CYAN),
            egui::StrokeKind::Middle,
        );
    }

    let p = ui.painter();
    let cy = rect.center().y;
    let icon_x = rect.left() + 14.0;

    if entry.is_dir {
        // Crisp vector folder icon
        let fr = Rect::from_center_size(Pos2::new(icon_x, cy + 1.0), Vec2::new(13.0, 9.5));
        p.rect_stroke(
            fr,
            CornerRadius::same(2),
            Stroke::new(1.3_f32, theme::ACCENT_AMBER),
            egui::StrokeKind::Middle,
        );
        let tab = Rect::from_min_size(Pos2::new(fr.left(), fr.top() - 2.5), Vec2::new(5.5, 2.5));
        p.rect_filled(tab, CornerRadius::same(1), theme::ACCENT_AMBER);
    } else {
        // Crisp vector JSON topology file icon
        let fr = Rect::from_center_size(Pos2::new(icon_x, cy), Vec2::new(11.0, 13.0));
        let col = if entry
            .path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("json"))
        {
            theme::ACCENT_CYAN
        } else {
            theme::TEXT_MUTED
        };
        p.rect_stroke(
            fr,
            CornerRadius::same(2),
            Stroke::new(1.2_f32, col),
            egui::StrokeKind::Middle,
        );
        p.line_segment(
            [Pos2::new(fr.left() + 2.5, cy - 2.0), Pos2::new(fr.right() - 2.5, cy - 2.0)],
            Stroke::new(1.1_f32, col),
        );
        p.line_segment(
            [Pos2::new(fr.left() + 2.5, cy + 2.0), Pos2::new(fr.right() - 4.0, cy + 2.0)],
            Stroke::new(1.1_f32, col),
        );
    }

    let name_col = if is_selected {
        Color32::WHITE
    } else if entry.is_dir {
        theme::ACCENT_AMBER
    } else {
        theme::TEXT_PRIMARY
    };
    let right_txt = if entry.is_dir {
        "Folder".to_string()
    } else {
        format_bytes(entry.size_bytes)
    };
    let _ = entry.modified_secs;
    let right_font = FontId::monospace(10.0);
    let right_galley = ui.fonts(|f| f.layout_no_wrap(right_txt, right_font, theme::TEXT_MUTED));
    let right_w = right_galley.size().x;
    let max_name_w = (rect.width() - 28.0 - right_w - 20.0).max(40.0);

    let name_font = FontId::proportional(12.0);
    let (display_name, truncated) = ellipsize_text(ui, &entry.name, &name_font, max_name_w);

    let name_clip = Rect::from_min_max(
        Pos2::new(rect.left() + 26.0, rect.top()),
        Pos2::new((rect.right() - right_w - 14.0).max(rect.left() + 28.0), rect.bottom()),
    );
    p.with_clip_rect(name_clip).text(
        Pos2::new(rect.left() + 28.0, cy),
        Align2::LEFT_CENTER,
        display_name,
        name_font,
        name_col,
    );

    p.galley(
        Pos2::new(rect.right() - 8.0 - right_w, cy - right_galley.size().y * 0.5),
        right_galley,
        theme::TEXT_MUTED,
    );

    if truncated {
        resp.on_hover_text(&entry.name)
    } else {
        resp
    }
}

fn ellipsize_text(ui: &egui::Ui, text: &str, font: &FontId, max_w: f32) -> (String, bool) {
    let fits = |s: &str| {
        ui.fonts(|f| f.layout_no_wrap(s.to_string(), font.clone(), Color32::WHITE).size().x)
            <= max_w
    };
    if fits(text) {
        return (text.to_string(), false);
    }
    let chars: Vec<char> = text.chars().collect();
    let mut lo = 0usize;
    let mut hi = chars.len();
    while lo < hi {
        let mid = (lo + hi + 1) / 2;
        let cand: String = chars[..mid].iter().collect::<String>() + "…";
        if fits(&cand) {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    let out = if lo == 0 {
        "…".to_string()
    } else {
        chars[..lo].iter().collect::<String>() + "…"
    };
    (out, true)
}

fn format_bytes(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run_frames_and_check_stable(dlg: &mut FileBrowserDialog, label: &str) {
        let ctx = egui::Context::default();
        let mut raw = egui::RawInput::default();
        raw.screen_rect = Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1440.0, 900.0)));
        let win_id = egui::Id::new("packet_forge_file_dialog");
        let mut sizes = Vec::new();
        for _ in 0..20 {
            let _ = ctx.run(raw.clone(), |ctx| {
                dlg.show(ctx);
            });
            if let Some(rect) = ctx.memory(|m| m.area_rect(win_id)) {
                sizes.push(rect.size());
            }
        }
        assert!(sizes.len() >= 15, "{label}: window rect was not recorded");
        let settled = sizes[2];
        let last = *sizes.last().unwrap();
        assert!(
            (last.x - settled.x).abs() < 0.01 && (last.y - settled.y).abs() < 0.01,
            "{label}: window size drifted! frame2={settled:?}, frame20={last:?}, all={sizes:?}"
        );
        assert!(
            last.x <= 720.0 && last.y <= 560.0,
            "{label}: window unexpectedly oversized: {last:?} (all={sizes:?})"
        );
    }

    #[test]
    fn file_dialog_window_does_not_infinitely_expand() {
        let mut load_dlg = FileBrowserDialog::default();
        load_dlg.open_load(None);
        run_frames_and_check_stable(&mut load_dlg, "Load");

        // Also test with many entries (overflowing ScrollArea)
        for i in 0..40 {
            load_dlg.entries.push(DirEntryInfo {
                name: format!("very_long_datacenter_topology_name_{i:02}.json"),
                path: PathBuf::from(format!("/tmp/very_long_datacenter_topology_name_{i:02}.json")),
                is_dir: false,
                size_bytes: 42_000,
                modified_secs: 0,
            });
        }
        run_frames_and_check_stable(&mut load_dlg, "Load+40Entries");

        let mut save_dlg = FileBrowserDialog::default();
        save_dlg.open_save_as(None, "my_datacenter.json");
        run_frames_and_check_stable(&mut save_dlg, "SaveAs");

        save_dlg.creating_folder = true;
        save_dlg.confirm_overwrite_for = Some(PathBuf::from("/tmp/existing_topology_long_name.json"));
        run_frames_and_check_stable(&mut save_dlg, "SaveAs+Overwrite+NewFolder");
    }

    #[test]
    fn file_dialog_validates_save_filenames_missing_dirs_and_load_targets() {
        let temp_root = std::env::temp_dir().join(format!(
            "pf_file_dialog_test_{}",
            std::process::id()
        ));
        let sub_dir = temp_root.join("subdir.json");
        let _ = fs::remove_dir_all(&temp_root);
        fs::create_dir_all(&sub_dir).expect("create temp dir");
        let hidden_file = temp_root.join(".hidden_topo.json");
        fs::write(&hidden_file, "{}").expect("write hidden file");

        // 1. Missing start_dir falls back cleanly without panicking
        let mut dlg = FileBrowserDialog::default();
        dlg.open_load(Some(Path::new("/tmp/pf_nonexistent_start_dir_xyz_99999")));
        assert!(dlg.current_dir.is_dir());

        // 2. Navigate to temp_root and verify invalid save filenames are rejected
        dlg.open_save_as(Some(&temp_root), "valid_lab");
        assert_eq!(
            dlg.resolve_save_target().unwrap(),
            temp_root.join("valid_lab.json")
        );
        for bad in [
            "",
            "   ",
            ".",
            "..",
            ".json",
            "folder/",
            "subdir.json",
            "bad\0name.json",
            "/tmp/pf_nonexistent_parent_xyz_99999/out.json",
        ] {
            dlg.filename_input = bad.to_string();
            assert!(
                dlg.resolve_save_target().is_err(),
                "expected invalid save target '{bad}' to be rejected"
            );
        }

        // 3. Non-existent load target is rejected and clears selection
        dlg.open_load(Some(&temp_root));
        let ghost = temp_root.join("deleted_topology.json");
        dlg.selected_file = Some(ghost.clone());
        assert!(!dlg.validate_load_target(&ghost));
        assert_eq!(dlg.selected_file, None);
        assert!(dlg.error_msg.is_some());

        // 4. Dotfile stays in entries so typing '.' in filter reveals it
        assert!(
            dlg.entries.iter().any(|e| e.name == ".hidden_topo.json"),
            "dotfiles should remain available for explicit '.' search"
        );

        let _ = fs::remove_dir_all(&temp_root);
    }
}
