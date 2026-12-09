//! Persistent Preferences state & WebView2 1.5.x migration.

use crate::{crt::WindowAnim, i18n::Lang, theme};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CloseAction {
    Keep,
    #[default]
    Hide,
    Close,
}

impl CloseAction {
    pub fn from_code(s: &str) -> Self {
        match s.trim() {
            "keep" => Self::Keep,
            "close" => Self::Close,
            _ => Self::Hide,
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            Self::Keep => "keep",
            Self::Hide => "hide",
            Self::Close => "close",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Keep => "Mantener launcher abierto",
            Self::Hide => "Ocultar launcher mientras juega",
            Self::Close => "Cerrar launcher completamente",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClockDateFormat {
    #[default]
    MonthDayYear,
    DayMonthYear,
    WeekdayDayMonth,
    WeekdayShortDate,
    DayMonthShortYear,
    NumericSlash,
    NumericDash,
    Hidden,
}

impl ClockDateFormat {
    pub const ALL: [(Self, &'static str); 8] = [
        (Self::MonthDayYear, "Octubre 28, 2026 (Mes Día, Año)"),
        (Self::DayMonthYear, "28 de Octubre, 2026 (Día Mes, Año)"),
        (Self::WeekdayDayMonth, "Miércoles, 28 de Octubre"),
        (Self::WeekdayShortDate, "Mié, 28 Oct"),
        (Self::DayMonthShortYear, "28 Oct 2026"),
        (Self::NumericSlash, "28/10/2026 (DD/MM/AAAA)"),
        (Self::NumericDash, "2026-10-28 (AAAA-MM-DD)"),
        (Self::Hidden, "Sin fecha (Ocultar)"),
    ];

    pub fn label(self) -> &'static str {
        Self::ALL
            .iter()
            .find(|(f, _)| *f == self)
            .map_or(Self::ALL[0].1, |(_, l)| *l)
    }

    pub fn format(self, year: u16, month: u16, day: u16, dow: u16, lang: Lang) -> String {
        let m_idx = usize::from(month.clamp(1, 12) - 1);
        let d_idx = usize::from(dow.min(6));
        let (months, months_short, days, days_short) = match lang {
            Lang::Es => (
                [
                    "Enero", "Febrero", "Marzo", "Abril", "Mayo", "Junio",
                    "Julio", "Agosto", "Septiembre", "Octubre", "Noviembre", "Diciembre",
                ],
                ["Ene", "Feb", "Mar", "Abr", "May", "Jun", "Jul", "Ago", "Sep", "Oct", "Nov", "Dic"],
                ["Domingo", "Lunes", "Martes", "Miércoles", "Jueves", "Viernes", "Sábado"],
                ["Dom", "Lun", "Mar", "Mié", "Jue", "Vie", "Sáb"],
            ),
            Lang::En => (
                [
                    "January", "February", "March", "April", "May", "June",
                    "July", "August", "September", "October", "November", "December",
                ],
                ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"],
                ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"],
                ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"],
            ),
        };
        match self {
            Self::MonthDayYear => format!("{} {}, {}", months[m_idx], day, year),
            Self::DayMonthYear => match lang {
                Lang::Es => format!("{} de {}, {}", day, months[m_idx], year),
                Lang::En => format!("{} {}, {}", day, months[m_idx], year),
            },
            Self::WeekdayDayMonth => match lang {
                Lang::Es => format!("{}, {} de {}", days[d_idx], day, months[m_idx]),
                Lang::En => format!("{}, {} {}", days[d_idx], months[m_idx], day),
            },
            Self::WeekdayShortDate => match lang {
                Lang::Es => format!("{}, {} {}", days_short[d_idx], day, months_short[m_idx]),
                Lang::En => format!("{}, {} {}", days_short[d_idx], months_short[m_idx], day),
            },
            Self::DayMonthShortYear => format!("{} {} {}", day, months_short[m_idx], year),
            Self::NumericSlash => format!("{day:02}/{month:02}/{year:04}"),
            Self::NumericDash => format!("{year:04}-{month:02}-{day:02}"),
            Self::Hidden => String::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum InstancePreset {
    #[default]
    Coverflow,
    Grid,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GridMode {
    #[default]
    Grid,
    Free,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GridFlow {
    #[default]
    Horizontal,
    Vertical,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum GridSort {
    #[default]
    NameAsc,
    NameDesc,
    Recent,
    Version,
    Mods,
    Date,
}

impl GridSort {
    pub const ALL: [(Self, &'static str); 6] = [
        (Self::NameAsc, "Nombre (A → Z)"),
        (Self::NameDesc, "Nombre (Z → A)"),
        (Self::Recent, "Recientes / Última jugada"),
        (Self::Version, "Versión de Minecraft (1.21 → 1.12)"),
        (Self::Mods, "Cantidad de Mods (Mayor a menor)"),
        (Self::Date, "Fecha de creación"),
    ];

}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GridGroup {
    #[default]
    None,
    Version,
    Loader,
    Category,
}

impl GridGroup {
    pub const ALL: [(Self, &'static str); 4] = [
        (Self::None, "Sin agrupar"),
        (Self::Version, "Agrupar por Versión de Minecraft"),
        (Self::Loader, "Agrupar por Loader (Forge, Fabric, NeoForge...)"),
        (Self::Category, "Agrupar por Favoritas y Resto"),
    ];

}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GridFolder {
    pub id: String,
    pub name: String,
    pub members: Vec<String>,
    pub pos: Option<[f32; 2]>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HomeGridSettings {
    pub mode: GridMode,
    pub snap: bool,
    pub auto_arrange: bool,
    pub flow: GridFlow,
    pub cols: u8, // 0 = auto
    pub rows: u8, // 0 = auto
    pub gap: u8,
    pub radius: u8,
    pub size: u8,
    pub sort: GridSort,
    pub group_by: GridGroup,
    pub free_positions: BTreeMap<String, [f32; 2]>,
    pub folders: Vec<GridFolder>,
    /// The recycle bin on the desktop: hidden (Ver > Mostrar papelera brings it back) and its cell.
    pub trash_hidden: bool,
    /// The grid's own auto-hide (the carousel keeps autohide_home_instances).
    pub autohide: bool,
    pub trash_pos: Option<[f32; 2]>,
}

impl Default for HomeGridSettings {
    fn default() -> Self {
        Self {
            mode: GridMode::Grid,
            snap: true,
            auto_arrange: false,
            flow: GridFlow::Horizontal,
            cols: 0,
            rows: 0,
            gap: 16,
            radius: 8,
            size: 64,
            sort: GridSort::NameAsc,
            group_by: GridGroup::None,
            free_positions: BTreeMap::new(),
            folders: Vec::new(),
            trash_hidden: false,
            autohide: false,
            trash_pos: None,
        }
    }
}

impl HomeGridSettings {
    pub fn sanitize(&mut self) {
        self.gap = self.gap.clamp(8, 48);
        self.radius = self.radius.clamp(0, 24);
        self.size = self.size.clamp(36, 140);
        if !matches!(self.cols, 0 | 1 | 2 | 3 | 4 | 5 | 6 | 8) {
            self.cols = 0;
        }
        if self.rows > 5 {
            self.rows = 0;
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiSettings {
    pub theme: String,
    pub theme_auto: bool,
    pub theme_auto_def: Option<theme::AutoThemeDef>,
    pub language: Lang,
    pub close_action: CloseAction,
    pub show_clock: bool,
    pub clock_show_ampm: bool,
    pub clock_date_override: Option<ClockDateFormat>,
    pub show_home_instances: bool,
    pub autohide_home_instances: bool,
    pub instance_preset: InstancePreset,
    pub grid: HomeGridSettings,
    pub window_anim: WindowAnim,
    pub console_blur: bool,
    pub console_autoscroll: bool,
    pub console_colors: bool,
    pub diff_glow: bool,
    pub diff_compact: bool,
    pub inst_badges: bool,
    pub inst_tilt: bool,
    pub server_ping: bool,
    pub server_motd: bool,
}

impl Default for UiSettings {
    fn default() -> Self {
        let close_action = fs::read_to_string(super::storage::native_dir().join("game-window.txt"))
            .ok()
            .map(|s| CloseAction::from_code(&s))
            .unwrap_or(CloseAction::Keep);
        Self {
            theme: theme::DEFAULT_THEME.to_owned(),
            theme_auto: false,
            theme_auto_def: None,
            language: Lang::Es,
            close_action,
            show_clock: true,
            clock_show_ampm: true,
            clock_date_override: None,
            show_home_instances: true,
            autohide_home_instances: false,
            instance_preset: InstancePreset::Coverflow,
            grid: HomeGridSettings::default(),
            window_anim: WindowAnim::Crt,
            console_blur: true,
            console_autoscroll: true,
            console_colors: true,
            diff_glow: true,
            diff_compact: false,
            inst_badges: true,
            inst_tilt: true,
            server_ping: true,
            server_motd: true,
        }
    }
}

impl UiSettings {
    const FILE: &'static str = "ui-settings.json";

    pub fn load_native() -> (Self, bool) {
        let path = super::storage::native_dir().join(Self::FILE);
        if let Ok(bytes) = fs::read(&path)
            && let Ok(mut s) = serde_json::from_slice::<Self>(&bytes)
        {
            s.sanitize();
            s.apply_globals();
            return (s, true);
        }
        let s = Self::default();
        s.apply_globals();
        (s, false)
    }

    pub fn migrate_webview(&mut self, keys: &BTreeMap<String, String>) {
        if let Some(t) = keys.get("ika_theme_color") {
            self.theme = theme::normalize_id(t).to_owned();
        }
        if let Some(a) = keys.get("ika_theme_auto") {
            self.theme_auto = a == "1" || a == "true";
        }
        if let Some(l) = keys.get("ika_launcher_language") {
            self.language = Lang::from_code(l);
        }
        if fs::metadata(super::storage::native_dir().join("game-window.txt")).is_err()
            && let Some(c) = keys.get("ika_launcher_close_action")
        {
            self.close_action = CloseAction::from_code(c);
        }
        if let Some(v) = keys.get("ika_ui_show_clock") {
            self.show_clock = v != "false";
        }
        if let Some(v) = keys.get("ika_ui_autohide_home_instances") {
            self.autohide_home_instances = v == "true";
        }
        if let Some(v) = keys.get("ika_window_anim") {
            self.window_anim = WindowAnim::from_code(v);
        }
        if let Some(v) = keys.get("ika_ui_console_blur") {
            self.console_blur = v != "false";
        }
        if let Some(v) = keys.get("ika_ui_console_autoscroll") {
            self.console_autoscroll = v != "false";
        }
        if let Some(v) = keys.get("ika_ui_console_colors") {
            self.console_colors = v != "false";
        }
        if let Some(v) = keys.get("ika_ui_diff_glow") {
            self.diff_glow = v != "false";
        }
        if let Some(v) = keys.get("ika_ui_diff_compact") {
            self.diff_compact = v == "true";
        }
        if let Some(v) = keys.get("ika_ui_inst_badges") {
            self.inst_badges = v != "false";
        }
        if let Some(v) = keys.get("ika_ui_inst_tilt") {
            self.inst_tilt = v != "false";
        }
        if let Some(v) = keys.get("ika_ui_server_ping") {
            self.server_ping = v != "false";
        }
        if let Some(v) = keys.get("ika_ui_server_motd") {
            self.server_motd = v != "false";
        }
        self.sanitize();
        self.apply_globals();
    }

    pub fn sanitize(&mut self) {
        self.theme = theme::normalize_id(&self.theme).to_owned();
        self.grid.sanitize();
    }

    pub fn apply_globals(&self) {
        crate::i18n::set_current(self.language);
        crate::crt::set_current_anim(self.window_anim);
    }

    pub fn active_theme(&self) -> theme::ActiveTheme {
        theme::ActiveTheme::from_settings(&self.theme, self.theme_auto, self.theme_auto_def)
    }

    pub fn save(&self) -> Result<(), String> {
        self.apply_globals();
        let _ = super::storage::save_native("game-window.txt", self.close_action.code().as_bytes());
        let bytes = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        super::storage::save_native(Self::FILE, &bytes)
    }

    pub fn reset_to_defaults(&mut self) -> Result<(), String> {
        let keep_folders = self.grid.folders.clone();
        let keep_pos = self.grid.free_positions.clone();
        *self = Self {
            close_action: CloseAction::Hide,
            ..Self::default()
        };
        self.grid.folders = keep_folders;
        self.grid.free_positions = keep_pos;
        self.save()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migrates_legacy_webview_keys_accurately() {
        let mut s = UiSettings::default();
        let mut keys = BTreeMap::new();
        keys.insert("ika_theme_color".into(), "crimson".into());
        keys.insert("ika_theme_auto".into(), "1".into());
        keys.insert("ika_launcher_language".into(), "en".into());
        keys.insert("ika_window_anim".into(), "hexaflux".into());
        keys.insert("ika_ui_console_blur".into(), "false".into());
        keys.insert("ika_ui_console_autoscroll".into(), "false".into());
        keys.insert("ika_ui_console_colors".into(), "false".into());
        keys.insert("ika_ui_diff_compact".into(), "true".into());
        keys.insert("ika_ui_inst_tilt".into(), "false".into());
        keys.insert("ika_ui_autohide_home_instances".into(), "true".into());
        s.migrate_webview(&keys);

        assert_eq!(s.theme, "crimson-coral");
        assert!(s.theme_auto);
        assert_eq!(s.language, Lang::En);
        assert_eq!(s.window_anim, WindowAnim::Hexaflux);
        assert!(!s.console_blur);
        assert!(!s.console_autoscroll);
        assert!(!s.console_colors);
        assert!(s.diff_compact);
        assert!(!s.inst_tilt);
        assert!(s.autohide_home_instances);

        crate::i18n::set_current(Lang::Es);
        crate::crt::set_current_anim(WindowAnim::Crt);
    }

    #[test]
    fn clock_date_formats_render_spanish_and_english_and_hidden() {
        assert_eq!(
            ClockDateFormat::MonthDayYear.format(2026, 11, 27, 5, Lang::Es),
            "Noviembre 27, 2026"
        );
        assert_eq!(
            ClockDateFormat::MonthDayYear.format(2026, 11, 27, 5, Lang::En),
            "November 27, 2026"
        );
        assert_eq!(
            ClockDateFormat::NumericSlash.format(2026, 11, 7, 5, Lang::Es),
            "07/11/2026"
        );
        assert_eq!(
            ClockDateFormat::NumericDash.format(2026, 11, 7, 5, Lang::En),
            "2026-11-07"
        );
        assert_eq!(
            ClockDateFormat::Hidden.format(2026, 11, 27, 5, Lang::Es),
            ""
        );
    }
}
