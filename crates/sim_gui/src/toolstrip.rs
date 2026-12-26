//! Simulink-style toolstrip: dark-blue tab bar (SIMULATION, DEBUG, MODELING,
//! FORMAT, APPS), sections of large/small icon buttons with captions, and a
//! quick-access toolbar on the right of the tab bar.
//!
//! The toolstrip only reports [`StripAction`]s; `app` performs them.
use crate::theme;
use crate::ui_icons::{paint_ui_icon, UiIcon};
use egui::{Align2, Color32, CornerRadius, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};

/// Height of the tab bar.
pub const TAB_H: f32 = 28.0;
/// Height of the toolstrip body (buttons + captions).
pub const BODY_H: f32 = 94.0;
const CAPTION_H: f32 = 18.0;
const NOT_YET: &str = "Not available in Simpylink yet";

/// Toolstrip tabs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StripTab {
    /// SIMULATION tab.
    Simulation,
    /// DEBUG tab.
    Debug,
    /// MODELING tab.
    Modeling,
    /// FORMAT tab.
    Format,
    /// APPS tab.
    Apps,
}

impl StripTab {
    /// All tabs in display order.
    pub const ALL: [StripTab; 5] = [
        StripTab::Simulation,
        StripTab::Debug,
        StripTab::Modeling,
        StripTab::Format,
        StripTab::Apps,
    ];
    /// Tab caption.
    pub fn label(self) -> &'static str {
        match self {
            StripTab::Simulation => "SIMULATION",
            StripTab::Debug => "DEBUG",
            StripTab::Modeling => "MODELING",
            StripTab::Format => "FORMAT",
            StripTab::Apps => "APPS",
        }
    }
}

/// Commands issued by the toolstrip.
#[derive(Debug, Clone, PartialEq)]
pub enum StripAction {
    /// New model.
    New,
    /// Open a model file.
    Open,
    /// Save the model.
    Save,
    /// Save the model under a new name.
    SaveAs,
    /// Show or hide the Library Browser.
    LibraryBrowser,
    /// Open the Model Settings dialog.
    ModelSettings,
    /// MODELING tab: open the Model Variables dialog (#157).
    ModelVariables,
    /// Start a simulation run.
    Run,
    /// Stop the running simulation.
    Stop,
    /// Set the stop time to the entered text (seconds).
    SetStopTime(String),
    /// Open the results viewer.
    DataInspector,
    /// Compile the model and show diagnostics without running.
    UpdateModel,
    /// Show or hide the diagnostics panel.
    Diagnostics,
    /// Group the selected blocks into a subsystem.
    CreateSubsystem,
    /// Undo the last edit.
    Undo,
    /// Redo the last undone edit.
    Redo,
    /// Cut the selection.
    Cut,
    /// Copy the selection.
    Copy,
    /// Paste at the last pointer position.
    Paste,
    /// Delete the selection.
    Delete,
    /// Select all blocks and lines.
    SelectAll,
    /// Zoom the canvas in.
    ZoomIn,
    /// Zoom the canvas out.
    ZoomOut,
    /// Set the canvas zoom to 100%.
    Zoom100,
    /// Fit the whole system in the canvas.
    FitView,
    /// Show the generated Python code.
    PythonCode,
    /// Save the generated Python code to a file.
    ExportPython,
    /// Export the model as an SLX file.
    ExportSlx,
    /// Quit the application.
    Quit,
    /// Scope window: Settings… (block parameters).
    ScopeSettings,
    /// Scope window: zoom/pan mode buttons.
    ScopeZoomIn,
    /// Scope window: zoom the time axis.
    ScopeZoomX,
    /// Scope window: zoom the value axis.
    ScopeZoomY,
    /// Scope window: pan.
    ScopePan,
    /// Scope window: Scale X & Y axes limits to the data.
    ScopeAutoscale,
    /// Scope window: show/hide the legend.
    ScopeLegend,
    /// Scope window: toggle vertical waveform cursors.
    ScopeCursors,
}

/// Read-only information the toolstrip needs to enable/label buttons.
#[derive(Debug, Clone, Default)]
pub struct StripInfo {
    /// True while a simulation is running.
    pub running: bool,
    /// True when there is something to undo.
    pub can_undo: bool,
    /// True when there is something to redo.
    pub can_redo: bool,
    /// Model stop time in seconds.
    pub stop_time: f64,
    /// Model revision; changed values refresh the toolbar editor.
    pub revision: u64,
    /// Document identity; a successful replacement discards old editor text.
    pub document_generation: u64,
    /// True when the Library Browser is shown.
    pub show_library: bool,
    /// True when the diagnostics panel is shown.
    pub show_diagnostics: bool,
    /// True when simulation results exist.
    pub has_results: bool,
    /// True when blocks or lines are selected.
    pub has_selection: bool,
}

/// Persistent toolstrip state (selected tab, stop-time text being edited).
#[derive(Debug, Clone)]
pub struct Toolstrip {
    /// Selected tab.
    pub tab: StripTab,
    stop_text: String,
    stop_rev: u64,
    stop_doc: u64,
    stop_value_bits: u64,
}

impl Default for Toolstrip {
    fn default() -> Self {
        Toolstrip {
            tab: StripTab::Simulation,
            stop_text: String::new(),
            stop_rev: u64::MAX,
            stop_doc: u64::MAX,
            stop_value_bits: 0,
        }
    }
}

/// Allocates a full-width toolstrip (tab bar + body), paints the tabs and
/// returns (whole rect, body rect, clicked tab index).
pub(crate) fn strip_frame(
    ui: &mut egui::Ui,
    salt: &str,
    labels: &[&str],
    selected: usize,
) -> (Rect, Rect, Option<usize>) {
    let (rect, _) = ui.allocate_exact_size(
        Vec2::new(ui.available_width(), TAB_H + BODY_H),
        Sense::hover(),
    );
    let painter = ui.painter().clone();
    let tab_rect = Rect::from_min_size(rect.min, Vec2::new(rect.width(), TAB_H));
    painter.rect_filled(tab_rect, CornerRadius::ZERO, theme::TAB_BAR);
    let body = Rect::from_min_max(Pos2::new(rect.left(), tab_rect.bottom()), rect.max);
    painter.rect_filled(body, CornerRadius::ZERO, theme::STRIP_BG);
    painter.line_segment(
        [body.left_bottom(), body.right_bottom()],
        Stroke::new(1.0, theme::BORDER),
    );
    let mut x = rect.left();
    let tab_font = FontId::proportional(13.0);
    let mut clicked = None;
    for (i, label) in labels.iter().enumerate() {
        let g = painter.layout_no_wrap(label.to_string(), tab_font.clone(), Color32::WHITE);
        let r = Rect::from_min_size(
            Pos2::new(x, tab_rect.top() + 3.0),
            Vec2::new(g.size().x + 32.0, TAB_H - 3.0),
        );
        let resp = ui.interact(r, ui.id().with(("tab", salt, i)), Sense::click());
        let is_sel = i == selected;
        if is_sel {
            painter.rect_filled(
                r,
                CornerRadius {
                    nw: 2,
                    ne: 2,
                    sw: 0,
                    se: 0,
                },
                theme::STRIP_BG,
            );
        } else if resp.hovered() {
            painter.rect_filled(r, CornerRadius::ZERO, theme::TAB_HOVER);
        }
        painter.text(
            r.center(),
            Align2::CENTER_CENTER,
            *label,
            tab_font.clone(),
            if is_sel { theme::TEXT } else { Color32::WHITE },
        );
        if resp.clicked() {
            clicked = Some(i);
        }
        x = r.right() + 2.0;
    }
    (rect, body, clicked)
}

/// One button description.
pub(crate) struct Btn {
    id: &'static str,
    icon: UiIcon,
    label: &'static str,
    enabled: bool,
    tip: &'static str,
    action: Option<StripAction>,
    checked: bool,
}

pub(crate) fn btn(
    id: &'static str,
    icon: UiIcon,
    label: &'static str,
    enabled: bool,
    tip: &'static str,
    action: StripAction,
) -> Btn {
    Btn {
        id,
        icon,
        label,
        enabled,
        tip,
        action: Some(action),
        checked: false,
    }
}

impl Btn {
    /// Marks the button as a pressed toggle.
    pub(crate) fn checked(mut self, on: bool) -> Btn {
        self.checked = on;
        self
    }
}

pub(crate) fn todo_btn(id: &'static str, icon: UiIcon, label: &'static str) -> Btn {
    Btn {
        id,
        icon,
        label,
        enabled: false,
        tip: NOT_YET,
        action: None,
        checked: false,
    }
}

pub(crate) struct Builder<'a> {
    ui: &'a mut egui::Ui,
    x: f32,
    top: f32,
    bottom: f32,
    actions: Vec<StripAction>,
}

impl<'a> Builder<'a> {
    /// Builder for the toolstrip body `body`.
    pub(crate) fn new(ui: &'a mut egui::Ui, body: Rect) -> Builder<'a> {
        Builder {
            ui,
            x: body.left() + 2.0,
            top: body.top(),
            bottom: body.bottom(),
            actions: vec![],
        }
    }

    /// Actions collected so far.
    pub(crate) fn take_actions(&mut self) -> Vec<StripAction> {
        std::mem::take(&mut self.actions)
    }

    fn painter(&self) -> egui::Painter {
        self.ui.painter().clone()
    }

    fn button_frame(&mut self, rect: Rect, b: &Btn) -> bool {
        let sense = if b.enabled {
            Sense::click()
        } else {
            Sense::hover()
        };
        let resp = self.ui.interact(rect, self.ui.id().with(b.id), sense);
        let painter = self.painter();
        if b.checked {
            painter.rect(
                rect,
                CornerRadius::same(2),
                theme::BUTTON_PRESSED,
                Stroke::new(1.0, Color32::from_rgb(0x7F, 0xB2, 0xDE)),
                StrokeKind::Inside,
            );
        } else if b.enabled && resp.is_pointer_button_down_on() {
            painter.rect_filled(rect, CornerRadius::same(2), theme::BUTTON_PRESSED);
        } else if b.enabled && resp.hovered() {
            painter.rect(
                rect,
                CornerRadius::same(2),
                theme::BUTTON_HOVER,
                Stroke::new(1.0, Color32::from_rgb(0xA9, 0xCA, 0xE8)),
                StrokeKind::Inside,
            );
        }
        let resp = resp.on_hover_text(b.tip);
        b.enabled && resp.clicked()
    }

    /// Large button: 32 px icon with a (possibly two-line) label below.
    pub(crate) fn big(&mut self, b: Btn) {
        let font = FontId::proportional(12.0);
        let painter = self.painter();
        let galley = painter.layout_no_wrap(b.label.to_string(), font.clone(), theme::TEXT);
        let w = (galley.size().x + 12.0).max(46.0);
        let rect = Rect::from_min_size(
            Pos2::new(self.x, self.top + 3.0),
            Vec2::new(w, self.bottom - CAPTION_H - self.top - 5.0),
        );
        let clicked = self.button_frame(rect, &b);
        let icon = Rect::from_center_size(
            Pos2::new(rect.center().x, rect.top() + 20.0),
            Vec2::splat(32.0),
        );
        paint_ui_icon(&painter, icon, b.icon, b.enabled);
        let col = if b.enabled {
            theme::TEXT
        } else {
            theme::DISABLED
        };
        for (i, line) in b.label.lines().enumerate() {
            painter.text(
                Pos2::new(rect.center().x, rect.top() + 40.0 + i as f32 * 14.0),
                Align2::CENTER_TOP,
                line,
                font.clone(),
                col,
            );
        }
        if clicked {
            if let Some(a) = b.action {
                self.actions.push(a);
            }
        }
        self.x += w + 2.0;
    }

    /// Column of up to three small buttons (16 px icon + label).
    pub(crate) fn smalls(&mut self, items: Vec<Btn>) {
        let font = FontId::proportional(12.0);
        let painter = self.painter();
        let w = items
            .iter()
            .map(|b| {
                painter
                    .layout_no_wrap(b.label.to_string(), font.clone(), theme::TEXT)
                    .size()
                    .x
            })
            .fold(0.0, f32::max)
            + 30.0;
        let row_h = 23.0;
        for (i, b) in items.into_iter().enumerate() {
            let rect = Rect::from_min_size(
                Pos2::new(self.x, self.top + 5.0 + i as f32 * row_h),
                Vec2::new(w, row_h - 1.0),
            );
            let clicked = self.button_frame(rect, &b);
            let icon = Rect::from_center_size(
                Pos2::new(rect.left() + 12.0, rect.center().y),
                Vec2::splat(16.0),
            );
            paint_ui_icon(&painter, icon, b.icon, b.enabled);
            let col = if b.enabled {
                theme::TEXT
            } else {
                theme::DISABLED
            };
            painter.text(
                Pos2::new(rect.left() + 25.0, rect.center().y),
                Align2::LEFT_CENTER,
                b.label,
                font.clone(),
                col,
            );
            if clicked {
                if let Some(a) = b.action {
                    self.actions.push(a);
                }
            }
        }
        self.x += w + 2.0;
    }

    /// Wraps the buttons added by `f` in a captioned section.
    pub(crate) fn section(&mut self, caption: &str, f: impl FnOnce(&mut Self)) {
        self.x += 6.0;
        let start = self.x;
        f(self);
        self.x += 6.0;
        let painter = self.painter();
        let cap_w = painter
            .layout_no_wrap(
                caption.to_string(),
                FontId::proportional(11.0),
                theme::CAPTION,
            )
            .size()
            .x;
        self.x = self.x.max(start + cap_w + 10.0);
        painter.text(
            Pos2::new((start + self.x) / 2.0, self.bottom - CAPTION_H / 2.0 - 1.0),
            Align2::CENTER_CENTER,
            caption,
            FontId::proportional(11.0),
            theme::CAPTION,
        );
        painter.line_segment(
            [
                Pos2::new(self.x, self.top + 6.0),
                Pos2::new(self.x, self.bottom - 4.0),
            ],
            Stroke::new(1.0, theme::BORDER),
        );
    }
}

// The logical matching used by InputState::consume_key deliberately accepts
// extra Alt/Shift modifiers. Commands require the exact advertised gesture.
fn consume_exact_key(
    input: &mut egui::InputState,
    modifiers: egui::Modifiers,
    key: egui::Key,
) -> bool {
    let mut found = false;
    input.events.retain(|event| {
        let hit = matches!(event, egui::Event::Key { key: ev_key, modifiers: ev_mods, pressed: true, .. }
            if *ev_key == key
                && ev_mods.matches_exact(modifiers)
                // On macOS Command and Control are independent physical keys.
                // egui's alias matcher accepts both; these shortcuts do not.
                && !(modifiers.command && ev_mods.mac_cmd && ev_mods.ctrl));
        found |= hit;
        !hit
    });
    found
}

/// Collect keyboard commands without executing them before the active editor is
/// rendered. Pointer and keyboard commands use one ordered frame batch.
pub(crate) fn shortcut_actions(ctx: &egui::Context) -> Vec<StripAction> {
    let cmd = egui::Modifiers::COMMAND;
    let cs = cmd | egui::Modifiers::SHIFT;
    ctx.input_mut(|i| {
        let mut actions = Vec::new();
        for (key, action) in [
            (egui::Key::N, StripAction::New),
            (egui::Key::O, StripAction::Open),
            (egui::Key::S, StripAction::Save),
        ] {
            if consume_exact_key(i, cmd, key) {
                actions.push(action);
            }
        }
        // If both commands arrive in one frame, Stop takes precedence.
        let stop = consume_exact_key(i, cs, egui::Key::T);
        let run = consume_exact_key(i, cmd, egui::Key::T);
        let f5 = consume_exact_key(i, egui::Modifiers::NONE, egui::Key::F5);
        if stop {
            actions.push(StripAction::Stop);
        } else if run || f5 {
            actions.push(StripAction::Run);
        }
        if consume_exact_key(i, cmd, egui::Key::D) {
            actions.push(StripAction::UpdateModel);
        }
        if consume_exact_key(i, cmd, egui::Key::E) {
            actions.push(StripAction::ModelSettings);
        }
        if consume_exact_key(i, cs, egui::Key::L) {
            actions.push(StripAction::LibraryBrowser);
        }
        actions
    })
}

impl Toolstrip {
    /// Draws the toolstrip into `ui` (full width) and returns the clicked actions.
    pub fn show(&mut self, ui: &mut egui::Ui, info: &StripInfo) -> Vec<StripAction> {
        self.show_with_shortcuts(ui, info, Vec::new())
    }

    /// A rejected draft is restored from the unchanged model next frame,
    /// without falsely advancing the model's revision.
    pub(crate) fn discard_stop_draft(&mut self) {
        self.stop_rev = u64::MAX;
    }

    pub(crate) fn show_with_shortcuts(
        &mut self,
        ui: &mut egui::Ui,
        info: &StripInfo,
        shortcuts: Vec<StripAction>,
    ) -> Vec<StripAction> {
        if self.stop_rev == u64::MAX
            || self.stop_doc != info.document_generation
            || self.stop_value_bits != info.stop_time.to_bits()
        {
            self.stop_text = format_number(info.stop_time);
        }
        // Unrelated edits in the same document must not lose a focused draft.
        self.stop_rev = info.revision;
        self.stop_doc = info.document_generation;
        self.stop_value_bits = info.stop_time.to_bits();
        let previous_tab = self.tab;
        let labels: Vec<&str> = StripTab::ALL.iter().map(|t| t.label()).collect();
        let sel = StripTab::ALL
            .iter()
            .position(|t| *t == self.tab)
            .unwrap_or(0);
        let (rect, body, clicked) = strip_frame(ui, "main", &labels, sel);
        if let Some(i) = clicked {
            if let Some(t) = StripTab::ALL.get(i) {
                self.tab = *t;
            }
        }
        let painter = ui.painter().clone();
        let tab_rect = Rect::from_min_size(rect.min, Vec2::new(rect.width(), TAB_H));
        let mut actions = vec![];

        // Quick access toolbar (right side of the tab bar).
        let qa: [(UiIcon, bool, &str, StripAction); 3] = [
            (UiIcon::Save, true, "Save (Ctrl+S)", StripAction::Save),
            (
                UiIcon::Undo,
                info.can_undo,
                "Undo (Ctrl+Z)",
                StripAction::Undo,
            ),
            (
                UiIcon::Redo,
                info.can_redo,
                "Redo (Ctrl+Y)",
                StripAction::Redo,
            ),
        ];
        let mut qx = rect.right() - 8.0 - 26.0 * qa.len() as f32 - 30.0;
        for (icon, enabled, tip, act) in qa {
            let r = Rect::from_min_size(Pos2::new(qx, tab_rect.top() + 2.0), Vec2::splat(24.0));
            let resp = ui.interact(
                r,
                ui.id().with(("qa", tip)),
                if enabled {
                    Sense::click()
                } else {
                    Sense::hover()
                },
            );
            if enabled && resp.hovered() {
                painter.rect_filled(r, CornerRadius::same(2), theme::TAB_HOVER);
            }
            painter.rect_filled(
                r.shrink(3.0),
                CornerRadius::same(2),
                Color32::from_rgb(0xF0, 0xF4, 0xF8),
            );
            paint_ui_icon(&painter, r.shrink(5.0), icon, enabled);
            if resp.on_hover_text(tip).clicked() && enabled {
                actions.push(act);
            }
            qx += 26.0;
        }
        let hr = Rect::from_min_size(Pos2::new(qx + 6.0, tab_rect.top() + 2.0), Vec2::splat(24.0));
        paint_ui_icon(&painter, hr.shrink(3.0), UiIcon::Help, true);
        ui.interact(hr, ui.id().with("qa-help"), Sense::hover())
            .on_hover_text("Simpylink — open-source block diagram simulator");

        // Body.
        let mut b = Builder {
            ui,
            x: body.left() + 2.0,
            top: body.top(),
            bottom: body.bottom(),
            actions,
        };
        match self.tab {
            StripTab::Simulation => {
                file_section(&mut b);
                b.section("LIBRARY", |b| {
                    let mut lb = btn(
                        "lib",
                        UiIcon::LibraryBrowser,
                        "Library\nBrowser",
                        true,
                        "Library Browser (Ctrl+Shift+L)",
                        StripAction::LibraryBrowser,
                    );
                    lb.checked = info.show_library;
                    b.big(lb);
                });
                b.section("PREPARE", |b| {
                    b.big(todo_btn("log", UiIcon::LogSignals, "Log\nSignals"));
                    b.big(btn(
                        "settings",
                        UiIcon::ModelSettings,
                        "Model\nSettings",
                        true,
                        "Model Settings (Ctrl+E)",
                        StripAction::ModelSettings,
                    ));
                });
                self.simulate_section(&mut b, info);
                b.section("REVIEW RESULTS", |b| {
                    b.big(btn(
                        "inspector",
                        UiIcon::DataInspector,
                        "Data\nInspector",
                        info.has_results,
                        "Open the Scope windows of this model with the latest results",
                        StripAction::DataInspector,
                    ));
                });
            }
            StripTab::Debug => {
                b.section("DIAGNOSTICS", |b| {
                    let mut d = btn(
                        "diag",
                        UiIcon::Diagnostics,
                        "Diagnostics",
                        true,
                        "Show or hide the Diagnostic Viewer",
                        StripAction::Diagnostics,
                    );
                    d.checked = info.show_diagnostics;
                    b.big(d);
                });
                b.section("PREPARE", |b| {
                    b.big(btn(
                        "update",
                        UiIcon::UpdateModel,
                        "Update\nModel",
                        true,
                        "Update Model (Ctrl+D)",
                        StripAction::UpdateModel,
                    ));
                });
                self.simulate_section(&mut b, info);
            }
            StripTab::Modeling => {
                b.section("EVALUATE & MANAGE", |b| {
                    b.big(btn(
                        "upd2",
                        UiIcon::UpdateModel,
                        "Update\nModel",
                        true,
                        "Update Model (Ctrl+D)",
                        StripAction::UpdateModel,
                    ));
                });
                b.section("SETUP", |b| {
                    b.big(btn(
                        "settings2",
                        UiIcon::ModelSettings,
                        "Model\nSettings",
                        true,
                        "Model Settings (Ctrl+E)",
                        StripAction::ModelSettings,
                    ));
                    b.big(btn(
                        "variables",
                        UiIcon::ModelSettings,
                        "Model\nVariables",
                        true,
                        "Model Variables",
                        StripAction::ModelVariables,
                    ));
                });
                b.section("COMPONENT", |b| {
                    b.big(btn(
                        "subsys",
                        UiIcon::Subsystem,
                        "Create\nSubsystem",
                        info.has_selection,
                        "Create Subsystem from Selection (Ctrl+G)",
                        StripAction::CreateSubsystem,
                    ));
                });
                b.section("EDIT", |b| {
                    b.smalls(vec![
                        btn(
                            "cut",
                            UiIcon::Cut,
                            "Cut",
                            info.has_selection,
                            "Ctrl+X",
                            StripAction::Cut,
                        ),
                        btn(
                            "copy",
                            UiIcon::Copy,
                            "Copy",
                            info.has_selection,
                            "Ctrl+C",
                            StripAction::Copy,
                        ),
                        btn(
                            "paste",
                            UiIcon::Paste,
                            "Paste",
                            true,
                            "Ctrl+V",
                            StripAction::Paste,
                        ),
                    ]);
                    b.smalls(vec![
                        btn(
                            "del",
                            UiIcon::Delete,
                            "Delete",
                            info.has_selection,
                            "Delete",
                            StripAction::Delete,
                        ),
                        btn(
                            "selall",
                            UiIcon::SelectAll,
                            "Select All",
                            true,
                            "Ctrl+A",
                            StripAction::SelectAll,
                        ),
                    ]);
                });
                self.simulate_section(&mut b, info);
            }
            StripTab::Format => {
                b.section("ZOOM", |b| {
                    b.big(btn(
                        "fit",
                        UiIcon::FitView,
                        "Fit to\nView",
                        true,
                        "Fit to View (Space)",
                        StripAction::FitView,
                    ));
                    b.smalls(vec![
                        btn(
                            "zin",
                            UiIcon::ZoomIn,
                            "Zoom In",
                            true,
                            "Ctrl++",
                            StripAction::ZoomIn,
                        ),
                        btn(
                            "zout",
                            UiIcon::ZoomOut,
                            "Zoom Out",
                            true,
                            "Ctrl+-",
                            StripAction::ZoomOut,
                        ),
                        btn(
                            "z100",
                            UiIcon::Zoom100,
                            "Zoom 100%",
                            true,
                            "Ctrl+0",
                            StripAction::Zoom100,
                        ),
                    ]);
                });
                b.section("FONT & PARAGRAPH", |b| {
                    b.big(todo_btn("font", UiIcon::Annotation, "Font\nStyle"));
                });
            }
            StripTab::Apps => {
                b.section("CODE GENERATION", |b| {
                    b.big(btn(
                        "pycode",
                        UiIcon::PythonCode,
                        "Python\nCode",
                        true,
                        "Show the Python code generated from this model",
                        StripAction::PythonCode,
                    ));
                    b.big(btn(
                        "pyexport",
                        UiIcon::ExportPython,
                        "Export\nPython",
                        true,
                        "Export the generated Python script…",
                        StripAction::ExportPython,
                    ));
                });
                b.section("SHARE", |b| {
                    b.big(btn(
                        "slx",
                        UiIcon::ExportSlx,
                        "Export\nSLX",
                        true,
                        "Export as SLX (experimental, not verified with Simulink R2026b)",
                        StripAction::ExportSlx,
                    ));
                });
            }
        }
        let mut actions = shortcuts;
        actions.extend(b.actions);
        let mut committed = false;
        actions.retain(|a| {
            if matches!(a, StripAction::SetStopTime(_)) {
                committed = true;
                false
            } else {
                true
            }
        });
        // A same-frame file/Run action or keyboard shortcut can occur before
        // lost_focus is collected. Commit the current draft exactly once first.
        // Switching tabs also removes the text editor from the frame.
        if self.stop_text.trim() != format_number(info.stop_time)
            && (committed || !actions.is_empty() || previous_tab != self.tab)
        {
            actions.insert(
                0,
                StripAction::SetStopTime(self.stop_text.trim().to_string()),
            );
        }
        actions
    }

    fn simulate_section(&mut self, b: &mut Builder, info: &StripInfo) {
        b.section("SIMULATE", |b| {
            // Stop Time / mode / Fast Restart column.
            let font = FontId::proportional(12.0);
            let painter = b.painter();
            let x0 = b.x;
            let col_w = 168.0;
            let top = b.top;
            let row = |i: usize| top + 6.0 + i as f32 * 24.0;
            painter.text(
                Pos2::new(x0 + 2.0, row(0) + 10.0),
                Align2::LEFT_CENTER,
                "Stop Time",
                font.clone(),
                theme::TEXT,
            );
            let edit_rect =
                Rect::from_min_size(Pos2::new(x0 + 66.0, row(0)), Vec2::new(col_w - 68.0, 21.0));
            let r = b.ui.put(
                edit_rect,
                egui::TextEdit::singleline(&mut self.stop_text)
                    .font(font.clone())
                    .vertical_align(egui::Align::Center),
            );
            let cancel = (r.has_focus() || r.lost_focus())
                && b.ui
                    .input_mut(|i| consume_exact_key(i, egui::Modifiers::NONE, egui::Key::Escape));
            if cancel {
                self.stop_text = format_number(info.stop_time);
                r.surrender_focus();
            } else if r.lost_focus()
                || (!r.has_focus() && self.stop_text.trim() != format_number(info.stop_time))
            {
                b.actions
                    .push(StripAction::SetStopTime(self.stop_text.trim().to_string()));
            }
            // Simulation mode (only Normal is supported).
            let mode =
                Rect::from_min_size(Pos2::new(x0 + 2.0, row(1)), Vec2::new(col_w - 4.0, 21.0));
            painter.rect(
                mode,
                CornerRadius::same(2),
                Color32::WHITE,
                Stroke::new(1.0, Color32::from_rgb(0xBC, 0xBC, 0xBC)),
                StrokeKind::Inside,
            );
            painter.text(
                Pos2::new(mode.left() + 6.0, mode.center().y),
                Align2::LEFT_CENTER,
                "Normal",
                font.clone(),
                theme::TEXT,
            );
            let c = Pos2::new(mode.right() - 10.0, mode.center().y);
            painter.add(egui::Shape::convex_polygon(
                vec![
                    c + Vec2::new(-4.0, -2.0),
                    c + Vec2::new(4.0, -2.0),
                    c + Vec2::new(0.0, 3.0),
                ],
                theme::CAPTION,
                Stroke::NONE,
            ));
            b.ui.interact(mode, b.ui.id().with("simmode"), Sense::hover())
                .on_hover_text("Simulation mode: only Normal is supported");
            let fr = Rect::from_min_size(Pos2::new(x0, row(2)), Vec2::new(col_w, 22.0));
            paint_ui_icon(
                &painter,
                Rect::from_center_size(
                    Pos2::new(fr.left() + 12.0, fr.center().y),
                    Vec2::splat(16.0),
                ),
                UiIcon::FastRestart,
                false,
            );
            painter.text(
                Pos2::new(fr.left() + 25.0, fr.center().y),
                Align2::LEFT_CENTER,
                "Fast Restart",
                font,
                theme::DISABLED,
            );
            b.ui.interact(fr, b.ui.id().with("fastrestart"), Sense::hover())
                .on_hover_text(NOT_YET);
            b.x += col_w + 4.0;
            b.big(todo_btn("stepback", UiIcon::StepBack, "Step\nBack"));
            b.big(btn(
                "run",
                UiIcon::Run,
                "Run",
                !info.running,
                "Run (Ctrl+T / F5)",
                StripAction::Run,
            ));
            b.big(todo_btn("stepfwd", UiIcon::StepForward, "Step\nForward"));
            b.big(btn(
                "stop",
                UiIcon::Stop,
                "Stop",
                info.running,
                "Stop (Ctrl+Shift+T)",
                StripAction::Stop,
            ));
        });
    }
}

fn file_section(b: &mut Builder) {
    b.section("FILE", |b| {
        b.big(btn(
            "new",
            UiIcon::New,
            "New",
            true,
            "New model (Ctrl+N)",
            StripAction::New,
        ));
        b.smalls(vec![
            btn(
                "open",
                UiIcon::Open,
                "Open",
                true,
                "Open… (Ctrl+O)",
                StripAction::Open,
            ),
            btn(
                "save",
                UiIcon::Save,
                "Save",
                true,
                "Save (Ctrl+S)",
                StripAction::Save,
            ),
            btn(
                "saveas",
                UiIcon::Save,
                "Save As",
                true,
                "Save As…",
                StripAction::SaveAs,
            ),
        ]);
    });
}

/// Formats a stop time the way Simulink shows it ("10", "0.5", "inf").
pub fn format_number(v: f64) -> String {
    if v.is_infinite() {
        if v > 0.0 {
            "inf".into()
        } else {
            "-inf".into()
        }
    } else if v == v.trunc() && v.abs() < 1e15 {
        format!("{}", v as i64)
    } else {
        format!("{v}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_format_like_simulink() {
        assert_eq!(format_number(10.0), "10");
        assert_eq!(format_number(0.5), "0.5");
        assert_eq!(format_number(f64::INFINITY), "inf");
    }

    #[test]
    fn tabs_have_simulink_order() {
        let l: Vec<_> = StripTab::ALL.iter().map(|t| t.label()).collect();
        assert_eq!(l, ["SIMULATION", "DEBUG", "MODELING", "FORMAT", "APPS"]);
    }
}

#[cfg(test)]
mod stop_order_review {
    use super::*;
    fn text_position(shape: &egui::Shape, needle: &str) -> Option<Pos2> {
        match shape {
            egui::Shape::Text(t) if t.galley.text() == needle => {
                Some(t.pos + t.galley.size() * 0.5)
            }
            egui::Shape::Vec(shapes) => shapes.iter().find_map(|s| text_position(s, needle)),
            _ => None,
        }
    }
    fn pointer(pos: Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }
    }
    fn key(key: egui::Key, modifiers: egui::Modifiers) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }
    }
    fn frame(
        ctx: &egui::Context,
        strip: &mut Toolstrip,
        events: Vec<egui::Event>,
    ) -> (Vec<StripAction>, Option<Pos2>, Pos2) {
        let mut actions = vec![];
        let mut new_pos = Pos2::ZERO;
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 820.0))),
                events,
                ..Default::default()
            },
            |ui| {
                let id = ui.id().with("new");
                actions = strip.show_with_shortcuts(
                    ui,
                    &StripInfo {
                        stop_time: 10.0,
                        revision: 1,
                        ..Default::default()
                    },
                    shortcut_actions(ctx),
                );
                new_pos = ui.ctx().read_response(id).unwrap().rect.center();
            },
        );
        let text = output
            .shapes
            .iter()
            .find_map(|s| text_position(&s.shape, "10"));
        output.textures_delta.clear();
        (actions, text, new_pos)
    }
    #[test]
    fn stop_time_commits_before_same_frame_new_click() {
        let ctx = egui::Context::default();
        let mut strip = Toolstrip::default();
        let (_, text, new) = frame(&ctx, &mut strip, vec![]);
        let edit = text.expect("visible Stop Time text");
        frame(
            &ctx,
            &mut strip,
            vec![egui::Event::PointerMoved(edit), pointer(edit, true)],
        );
        frame(&ctx, &mut strip, vec![pointer(edit, false)]);
        frame(
            &ctx,
            &mut strip,
            vec![
                key(
                    egui::Key::A,
                    egui::Modifiers {
                        ctrl: true,
                        command: true,
                        ..Default::default()
                    },
                ),
                egui::Event::Text("23".into()),
            ],
        );
        assert_eq!(strip.stop_text, "23");
        let (actions, _, _) = frame(
            &ctx,
            &mut strip,
            vec![
                egui::Event::PointerMoved(new),
                pointer(new, true),
                pointer(new, false),
            ],
        );
        eprintln!("actual toolbar same-frame actions={actions:?}");
        assert_eq!(
            actions,
            vec![StripAction::SetStopTime("23".into()), StripAction::New]
        );
    }

    #[test]
    fn focused_stop_draft_precedes_real_new_open_save_and_run_shortcuts() {
        for (key_code, expected) in [
            (egui::Key::N, StripAction::New),
            (egui::Key::O, StripAction::Open),
            (egui::Key::S, StripAction::Save),
            (egui::Key::T, StripAction::Run),
        ] {
            let ctx = egui::Context::default();
            let mut strip = Toolstrip::default();
            let (_, text, _) = frame(&ctx, &mut strip, vec![]);
            let edit = text.expect("visible Stop Time text");
            frame(
                &ctx,
                &mut strip,
                vec![egui::Event::PointerMoved(edit), pointer(edit, true)],
            );
            frame(&ctx, &mut strip, vec![pointer(edit, false)]);
            let mods = egui::Modifiers {
                ctrl: true,
                command: true,
                ..Default::default()
            };
            frame(
                &ctx,
                &mut strip,
                vec![key(egui::Key::A, mods), egui::Event::Text("23".into())],
            );
            assert_eq!(strip.stop_text, "23");
            let (actions, _, _) = frame(&ctx, &mut strip, vec![key(key_code, mods)]);
            assert_eq!(
                actions,
                vec![StripAction::SetStopTime("23".into()), expected]
            );
        }
    }

    #[test]
    fn precommit_uses_current_document_and_confirmation_before_new_or_open() {
        use crate::state::{AppState, PendingAction};
        let mut st = AppState::new();
        let actions = st
            .prepare_strip_actions(vec![
                StripAction::New,
                StripAction::SetStopTime("23".into()),
            ])
            .unwrap();
        assert_eq!(actions, vec![StripAction::New]);
        assert_eq!(st.doc.model.config.stop_time, 23.0);
        assert!(st.doc.history.is_dirty());
        assert!(!st.request(PendingAction::New));
        assert!(st.modal_open());
        assert!(st
            .prepare_strip_actions(vec![
                StripAction::SetStopTime("99".into()),
                StripAction::New
            ])
            .is_none());
        assert_eq!(st.doc.model.config.stop_time, 23.0);
        st.confirm = None; // Cancel preserves the now-committed original document.
        assert_eq!(st.doc.model.config.stop_time, 23.0);
        assert!(!st.request(PendingAction::New));
        st.perform(PendingAction::New);
        assert_eq!(st.doc.model.config.stop_time, 10.0);
        assert!(!st.doc.history.is_dirty());

        let dir = tempfile::tempdir().unwrap();
        let other = dir.path().join("other.json");
        let mut model = sim_core::model::Model::new("other");
        model.config.stop_time = 12.0;
        sim_core::json::save_to_path(&model, &other).unwrap();
        let actions = st
            .prepare_strip_actions(vec![
                StripAction::Open,
                StripAction::SetStopTime("17".into()),
            ])
            .unwrap();
        assert_eq!(actions, vec![StripAction::Open]);
        assert!(!st.request(PendingAction::Open(other.clone())));
        assert_eq!(st.doc.model.config.stop_time, 17.0);
        st.confirm = None;
        assert_eq!(st.doc.model.config.stop_time, 17.0);
        assert!(!st.request(PendingAction::Open(other.clone())));
        st.perform(PendingAction::Open(other));
        assert_eq!(st.doc.model.config.stop_time, 12.0);
        assert!(!st.doc.history.is_dirty());
    }

    #[test]
    fn save_and_actual_run_receive_committed_stop_value_invalid_is_noop() {
        use crate::state::{AppState, SaveResult};
        let mut st = AppState::new();
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("save.json");
        st.save_as(&file).unwrap();
        let revision = st.revision;
        for text in ["bad", "inf", "NaN", "-1", "0"] {
            assert!(st
                .prepare_strip_actions(vec![
                    StripAction::Save,
                    StripAction::SetStopTime(text.into())
                ])
                .is_none());
            assert_eq!(st.revision, revision);
            assert!(!st.doc.history.is_dirty());
            assert_eq!(st.doc.model.config.stop_time, 10.0);
        }
        let actions = st
            .prepare_strip_actions(vec![
                StripAction::Save,
                StripAction::SetStopTime("10".into()),
            ])
            .unwrap();
        assert_eq!(actions, vec![StripAction::Save]);
        assert_eq!(st.revision, revision);
        let actions = st
            .prepare_strip_actions(vec![
                StripAction::Save,
                StripAction::SetStopTime("23".into()),
            ])
            .unwrap();
        assert_eq!(actions, vec![StripAction::Save]);
        assert!(matches!(st.save().unwrap(), SaveResult::Saved));
        assert_eq!(
            sim_core::json::load_from_path(&file)
                .unwrap()
                .config
                .stop_time,
            23.0
        );

        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/models/step_gain_scope.json");
        st.open_path(&fixture).unwrap();
        let actions = st
            .prepare_strip_actions(vec![
                StripAction::Run,
                StripAction::SetStopTime("1.5".into()),
            ])
            .unwrap();
        assert_eq!(actions, vec![StripAction::Run]);
        st.start_run();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while st.sim.is_running() && std::time::Instant::now() < deadline {
            st.poll_sim();
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        st.poll_sim();
        assert_eq!(
            st.results
                .as_ref()
                .expect("actual generated run")
                .time
                .last()
                .copied(),
            Some(1.5)
        );
    }

    #[test]
    fn escape_discards_stop_editor_draft_before_new() {
        let ctx = egui::Context::default();
        let mut strip = Toolstrip::default();
        let (_, text, new) = frame(&ctx, &mut strip, vec![]);
        let edit = text.expect("visible Stop Time text");
        frame(
            &ctx,
            &mut strip,
            vec![egui::Event::PointerMoved(edit), pointer(edit, true)],
        );
        frame(&ctx, &mut strip, vec![pointer(edit, false)]);
        let mods = egui::Modifiers {
            ctrl: true,
            command: true,
            ..Default::default()
        };
        frame(
            &ctx,
            &mut strip,
            vec![key(egui::Key::A, mods), egui::Event::Text("23".into())],
        );
        assert_eq!(strip.stop_text, "23");
        let (actions, _, _) = frame(
            &ctx,
            &mut strip,
            vec![key(egui::Key::Escape, egui::Modifiers::NONE)],
        );
        assert!(actions.is_empty());
        assert_eq!(strip.stop_text, "10");
        let (actions, _, _) = frame(
            &ctx,
            &mut strip,
            vec![
                egui::Event::PointerMoved(new),
                pointer(new, true),
                pointer(new, false),
            ],
        );
        assert_eq!(actions, vec![StripAction::New]);
        strip.discard_stop_draft();
        assert_eq!(strip.stop_rev, u64::MAX);
    }

    #[test]
    fn unrelated_revision_retains_draft_and_replacement_resets_it() {
        let ctx = egui::Context::default();
        let mut strip = Toolstrip::default();
        let (_, text, _) = frame(&ctx, &mut strip, vec![]);
        let edit = text.expect("visible Stop Time text");
        frame(
            &ctx,
            &mut strip,
            vec![egui::Event::PointerMoved(edit), pointer(edit, true)],
        );
        frame(&ctx, &mut strip, vec![pointer(edit, false)]);
        let mods = egui::Modifiers {
            ctrl: true,
            command: true,
            ..Default::default()
        };
        frame(
            &ctx,
            &mut strip,
            vec![key(egui::Key::A, mods), egui::Event::Text("23".into())],
        );
        assert_eq!(strip.stop_text, "23");
        let mut actions = vec![];
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 820.0))),
                ..Default::default()
            },
            |ui| {
                actions = strip.show(
                    ui,
                    &StripInfo {
                        stop_time: 10.0,
                        revision: 2,
                        document_generation: 0,
                        ..Default::default()
                    },
                );
            },
        );
        output.textures_delta.clear();
        assert!(actions.is_empty());
        assert_eq!(strip.stop_text, "23");
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 820.0))),
                ..Default::default()
            },
            |ui| {
                actions = strip.show(
                    ui,
                    &StripInfo {
                        stop_time: 10.0,
                        revision: 3,
                        document_generation: 1,
                        ..Default::default()
                    },
                );
            },
        );
        output.textures_delta.clear();
        assert!(actions.is_empty());
        assert_eq!(strip.stop_text, "10");
    }

    #[test]
    fn invalid_close_is_recoverable_and_failed_save_or_open_keeps_committed_draft() {
        use crate::state::{AppState, PendingAction};
        let mut st = AppState::new();
        assert!(st
            .prepare_strip_actions(vec![
                StripAction::Quit,
                StripAction::SetStopTime("bad".into())
            ])
            .is_none());
        assert!(!st.quit_confirmed);
        assert!(!st.doc.history.is_dirty());
        let actions = st.prepare_strip_actions(vec![StripAction::Quit]).unwrap();
        assert_eq!(actions, vec![StripAction::Quit]);
        assert!(st.request(PendingAction::Quit));
        assert!(st.quit_confirmed);

        let mut st = AppState::new();
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("missing").join("no.json");
        let actions = st
            .prepare_strip_actions(vec![
                StripAction::Save,
                StripAction::SetStopTime("23".into()),
                StripAction::SetStopTime("23".into()),
            ])
            .unwrap();
        assert_eq!(actions, vec![StripAction::Save]);
        assert!(st.save_as(&missing).is_err());
        assert_eq!(st.doc.model.config.stop_time, 23.0);
        assert!(st.doc.history.is_dirty());
        st.undo();
        assert_eq!(st.doc.model.config.stop_time, 10.0);
        assert!(
            !st.doc.history.can_undo(),
            "duplicate commit must not create extra history"
        );
        st.redo();
        assert_eq!(st.doc.model.config.stop_time, 23.0);
        assert!(!st.request(PendingAction::Open(missing.clone())));
        st.perform(PendingAction::Open(missing));
        assert!(!st.modal_open());
        assert_eq!(st.doc.model.config.stop_time, 23.0);
        assert!(st.doc.history.is_dirty());
        assert!(!st.request(PendingAction::Quit));
        st.confirm = None;
        assert!(!st.quit_confirmed);
        assert_eq!(st.doc.model.config.stop_time, 23.0);
    }
    #[test]
    fn shifted_stop_shortcut_is_not_consumed_as_plain_run() {
        let ctx = egui::Context::default();
        let mut strip = Toolstrip::default();
        frame(&ctx, &mut strip, vec![]);
        let mods = egui::Modifiers {
            ctrl: true,
            command: true,
            shift: true,
            ..Default::default()
        };
        let (actions, _, _) = frame(&ctx, &mut strip, vec![key(egui::Key::T, mods)]);
        eprintln!("actual Ctrl+Shift+T actions={actions:?}");
        assert_eq!(actions, vec![StripAction::Stop]);
        let mods = egui::Modifiers {
            ctrl: true,
            command: true,
            ..Default::default()
        };
        let (actions, _, _) = frame(&ctx, &mut strip, vec![key(egui::Key::T, mods)]);
        assert_eq!(actions, vec![StripAction::Run]);
    }

    #[test]
    fn invalid_stop_draft_does_not_prevent_stopping_an_actual_run_but_modal_blocks_input() {
        use crate::state::{AppState, PendingAction};
        let mut st = AppState::new();
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/models/step_gain_scope.json");
        st.open_path(&fixture).unwrap();
        let mut config = st.doc.model.config.clone();
        config.stop_time = 250.0;
        config.output_step = 0.001;
        assert!(st.execute(sim_core::edit::Command::SetConfig { config }));
        st.start_run();
        std::thread::sleep(std::time::Duration::from_millis(100));
        assert!(st.sim.is_running());
        assert!(!st.request(PendingAction::New));
        assert!(st
            .prepare_strip_actions(vec![
                StripAction::SetStopTime("bad".into()),
                StripAction::Stop
            ])
            .is_none());
        std::thread::sleep(std::time::Duration::from_millis(100));
        st.poll_sim();
        assert!(
            st.sim.is_running(),
            "modal must not dispatch Stop behind confirmation"
        );
        st.confirm = None;
        let revision = st.revision;
        assert!(st
            .prepare_strip_actions(vec![
                StripAction::SetStopTime("bad".into()),
                StripAction::Stop,
                StripAction::New
            ])
            .is_none());
        assert_eq!(st.revision, revision);
        assert_eq!(st.doc.model.config.stop_time, 250.0);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while st.sim.is_running() && std::time::Instant::now() < deadline {
            st.poll_sim();
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        st.poll_sim();
        assert!(!st.sim.is_running());
        assert_eq!(st.status, "Stopped");
        assert_eq!(st.doc.model.config.stop_time, 250.0);
        assert!(!st.modal_open());
    }
}

#[cfg(test)]
mod independent_stop_order_review {
    use super::*;
    use crate::canvas::widget::CanvasWidget;
    use crate::state::AppState;

    fn input(events: Vec<egui::Event>) -> egui::RawInput {
        egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 820.0))),
            events,
            ..Default::default()
        }
    }
    fn key(key: egui::Key, m: egui::Modifiers) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: m,
        }
    }
    fn pointer(pos: Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }
    }
    fn text_pos(shape: &egui::Shape, needle: &str) -> Option<Pos2> {
        match shape {
            egui::Shape::Text(t) if t.galley.text() == needle => {
                Some(t.pos + t.galley.size() * 0.5)
            }
            egui::Shape::Vec(ss) => ss.iter().find_map(|s| text_pos(s, needle)),
            _ => None,
        }
    }

    #[test]
    fn actual_escape_in_stop_time_does_not_also_navigate_hovered_subsystem_canvas() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx);
        let mut strip = Toolstrip::default();
        let mut st = AppState::new();
        let sub = st
            .add_block_at("SubSystem", sim_core::geom::Point::new(50.0, 50.0))
            .unwrap();
        st.open_subsystem(sub);
        assert!(!st.doc.path.is_root());
        let mut hover = None;
        let mut draw = |st: &mut AppState, strip: &mut Toolstrip, events| {
            let mut canvas = Rect::NOTHING;
            let mut canvas_actions = Vec::new();
            let mut strip_actions = Vec::new();
            let out = ctx.run_ui(input(events), |ui| {
                let shortcuts = shortcut_actions(ui.ctx());
                strip_actions = egui::Panel::top(egui::Id::new("toolstrip"))
                    .resizable(false)
                    .show(ui, |ui| {
                        strip.show_with_shortcuts(
                            ui,
                            &StripInfo {
                                stop_time: st.doc.model.config.stop_time,
                                revision: st.revision,
                                document_generation: st.document_generation,
                                ..Default::default()
                            },
                            shortcuts,
                        )
                    })
                    .inner;
                st.prepare_strip_actions(strip_actions.clone());
                egui::CentralPanel::default().show(ui, |ui| {
                    canvas = ui.max_rect();
                    canvas_actions = CanvasWidget {
                        model: &st.doc.model,
                        path: &st.doc.path,
                        controller: &mut st.canvas,
                        hover_pos: &mut hover,
                        routes: None,
                        display_values: None,
                    }
                    .show(ui);
                    st.handle_actions(canvas_actions.clone());
                });
            });
            let text = out.shapes.iter().find_map(|s| text_pos(&s.shape, "10"));
            out.drop_without_applying_deltas();
            (text, canvas, strip_actions, canvas_actions)
        };
        draw(&mut st, &mut strip, vec![]);
        let (text, canvas, _, _) = draw(&mut st, &mut strip, vec![]);
        let p = text.expect("actual Stop Time label");
        draw(
            &mut st,
            &mut strip,
            vec![egui::Event::PointerMoved(p), pointer(p, true)],
        );
        draw(&mut st, &mut strip, vec![pointer(p, false)]);
        let mods = egui::Modifiers {
            ctrl: true,
            command: true,
            ..Default::default()
        };
        draw(
            &mut st,
            &mut strip,
            vec![key(egui::Key::A, mods), egui::Event::Text("23".into())],
        );
        assert_eq!(strip.stop_text, "23");
        let hovered = canvas.center();
        draw(
            &mut st,
            &mut strip,
            vec![egui::Event::PointerMoved(hovered)],
        );
        assert!(!st.doc.path.is_root());
        let (_, _, strip_action, canvas_action) = draw(
            &mut st,
            &mut strip,
            vec![key(egui::Key::Escape, egui::Modifiers::NONE)],
        );
        eprintln!(
            "Escape actions strip={strip_action:?} canvas={canvas_action:?}, path={:?}",
            st.doc.path
        );
        assert_eq!(strip.stop_text, "10");
        assert_eq!(st.doc.model.config.stop_time, 10.0);
        assert!(
            !st.doc.path.is_root(),
            "Escape cancelling a focused Stop Time draft must not also leave the subsystem"
        );
        // Holding Escape after cancellation must not propagate to the canvas.
        draw(
            &mut st,
            &mut strip,
            vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: true,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(!st.doc.path.is_root());
        // Positive control: release the previous key before a new physical press.
        draw(
            &mut st,
            &mut strip,
            vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: false,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        draw(
            &mut st,
            &mut strip,
            vec![key(egui::Key::Escape, egui::Modifiers::NONE)],
        );
        assert!(st.doc.path.is_root());
    }

    #[test]
    fn explicit_modifiers_only_for_run_stop_and_f5() {
        let mut failures = vec![];
        for (name, k, mods, expected) in [
            (
                "Ctrl+T",
                egui::Key::T,
                egui::Modifiers {
                    ctrl: true,
                    command: true,
                    ..Default::default()
                },
                vec![StripAction::Run],
            ),
            (
                "Ctrl+Shift+T",
                egui::Key::T,
                egui::Modifiers {
                    ctrl: true,
                    command: true,
                    shift: true,
                    ..Default::default()
                },
                vec![StripAction::Stop],
            ),
            (
                "Ctrl+Alt+T",
                egui::Key::T,
                egui::Modifiers {
                    ctrl: true,
                    command: true,
                    alt: true,
                    ..Default::default()
                },
                vec![],
            ),
            (
                "Ctrl+Alt+Shift+T",
                egui::Key::T,
                egui::Modifiers {
                    ctrl: true,
                    command: true,
                    alt: true,
                    shift: true,
                    ..Default::default()
                },
                vec![],
            ),
            (
                "F5",
                egui::Key::F5,
                egui::Modifiers::NONE,
                vec![StripAction::Run],
            ),
            ("Shift+F5", egui::Key::F5, egui::Modifiers::SHIFT, vec![]),
            (
                "Mac Cmd+T",
                egui::Key::T,
                egui::Modifiers {
                    mac_cmd: true,
                    command: true,
                    ..Default::default()
                },
                vec![StripAction::Run],
            ),
            (
                "Mac Cmd+Shift+T",
                egui::Key::T,
                egui::Modifiers {
                    mac_cmd: true,
                    command: true,
                    shift: true,
                    ..Default::default()
                },
                vec![StripAction::Stop],
            ),
            (
                "Mac Cmd+Alt+T",
                egui::Key::T,
                egui::Modifiers {
                    mac_cmd: true,
                    command: true,
                    alt: true,
                    ..Default::default()
                },
                vec![],
            ),
            (
                "Mac Ctrl+T (no Cmd)",
                egui::Key::T,
                egui::Modifiers {
                    ctrl: true,
                    ..Default::default()
                },
                vec![],
            ),
            (
                "Mac Ctrl+Cmd+T",
                egui::Key::T,
                egui::Modifiers {
                    mac_cmd: true,
                    command: true,
                    ctrl: true,
                    ..Default::default()
                },
                vec![],
            ),
            (
                "Mac Ctrl+Cmd+Shift+T",
                egui::Key::T,
                egui::Modifiers {
                    mac_cmd: true,
                    command: true,
                    ctrl: true,
                    shift: true,
                    ..Default::default()
                },
                vec![],
            ),
            (
                "Mac Cmd+S",
                egui::Key::S,
                egui::Modifiers {
                    mac_cmd: true,
                    command: true,
                    ..Default::default()
                },
                vec![StripAction::Save],
            ),
            (
                "Mac Ctrl+Cmd+S",
                egui::Key::S,
                egui::Modifiers {
                    mac_cmd: true,
                    command: true,
                    ctrl: true,
                    ..Default::default()
                },
                vec![],
            ),
            (
                "Ctrl+S",
                egui::Key::S,
                egui::Modifiers {
                    ctrl: true,
                    command: true,
                    ..Default::default()
                },
                vec![StripAction::Save],
            ),
        ] {
            let ctx = egui::Context::default();
            let mut actions = vec![];
            ctx.run_ui(input(vec![key(k, mods)]), |ui| {
                actions = shortcut_actions(ui.ctx());
            })
            .drop_without_applying_deltas();
            eprintln!("{name}: {actions:?}");
            if actions != expected {
                failures.push((name, actions, expected));
            }
        }
        assert!(
            failures.is_empty(),
            "unassigned extra modifiers emitted commands: {failures:?}"
        );
    }
}
