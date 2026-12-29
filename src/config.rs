//! Configuración persistente (istmora.json, junto al ejecutable).
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
pub enum PinKind {
    #[serde(alias = "Finder")]
    Explorer,
    #[serde(alias = "Launchpad")]
    Start,
    App,
    /// Elementos de versiones anteriores que ya no son anclas.
    #[serde(alias = "TaskView", alias = "Calendar", alias = "Clock")]
    Retired,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Pin {
    pub kind: PinKind,
    pub name: String,
    /// Ruta, acceso directo o `shell:AppsFolder\AUMID` que se lanza.
    pub target: String,
    pub args: String,
    /// Origen alternativo del icono (vacío = `target`).
    pub icon: String,
    /// Ejecutable normalizado, para emparejar ventanas.
    pub exe: String,
    pub aumid: String,
}

impl Default for Pin {
    fn default() -> Self {
        Pin {
            kind: PinKind::App,
            name: String::new(),
            target: String::new(),
            args: String::new(),
            icon: String::new(),
            exe: String::new(),
            aumid: String::new(),
        }
    }
}

impl Pin {
    pub fn builtin(kind: PinKind) -> Self {
        let name = match kind {
            PinKind::Explorer => "Explorador de archivos",
            PinKind::Start => "Inicio",
            PinKind::App | PinKind::Retired => "",
        };
        Pin { kind, name: name.into(), ..Default::default() }
    }
    pub fn icon_src(&self) -> &str {
        if self.icon.is_empty() { &self.target } else { &self.icon }
    }
    pub fn id(&self) -> String {
        match self.kind {
            PinKind::App if !self.aumid.is_empty() => format!("app:{}", self.aumid.to_lowercase()),
            PinKind::App if !self.exe.is_empty() => format!("app:{}|{}", self.exe, self.args),
            PinKind::App => format!("app:{}|{}", self.target.to_lowercase(), self.args),
            k => format!("{k:?}"),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
pub enum Pos {
    Bottom,
    Left,
    Right,
}

/// Cómo se reparten las regiones.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
pub enum Layout {
    /// Los sitios de la barra de Windows: Widgets en un extremo, apps en el centro y bandeja en el otro.
    Windows,
    /// Todo junto en el centro.
    Compact,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
pub enum Theme {
    Auto,
    Light,
    Dark,
    Glass,
    Shoreline,
    Ember,
    Meadow,
    NightLake,
}

impl Theme {
    pub fn is_glass(self) -> bool {
        !matches!(self, Theme::Auto | Theme::Light | Theme::Dark)
    }
}

/// Placa detrás de los botones de trazo (Widgets, Vista de tareas, bandeja y ajustes).
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
pub enum Tiles {
    None,
    Square,
    Circle,
}

/// Cuándo se pasa al estilo de noche.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
pub enum Night {
    Off,
    Sunset,
    Hours,
}

/// Los que valen para la noche.
pub const NIGHT_THEMES: [Theme; 3] = [Theme::Dark, Theme::Ember, Theme::NightLake];

const VERSION: u32 = 8;
/// Lo que tiñe el cristal: deja ver los colores de detrás.
const GLASS_OPACITY: f32 = 0.38;
/// Los módulos son casi opacos, como los paneles oscuros de Windows 11.
const OPACITY: f32 = 0.94;
/// Con este tamaño el dock ocupa lo mismo que la barra de Windows 11 (48 px a escala 100 %).
const NATIVE_SIZE: f32 = 30.0;

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Config {
    /// Sin este campo, el archivo es de la primera versión.
    #[serde(default)]
    pub version: u32,
    pub position: Pos,
    pub layout: Layout,
    /// El estilo base, el de día.
    pub theme: Theme,
    pub night: Night,
    pub night_theme: Theme,
    /// Minutos del día, para `Night::Hours`.
    pub night_from: u16,
    pub night_to: u16,
    /// Latitud y longitud del lugar elegido para el tiempo en la isla.
    pub place: Option<(f64, f64)>,
    #[serde(skip)]
    pub night_now: bool,
    pub size: f32,
    pub magnify: bool,
    pub magnified: f32,
    pub opacity: f32,
    /// La misma opacidad, para los estilos de cristal.
    pub glass_opacity: f32,
    pub tiles: Tiles,
    /// La isla lleva el mismo estilo que el dock.
    pub match_island: bool,
    pub autohide: bool,
    /// Se oculta solo mientras una ventana ocupa su sitio.
    pub smart_hide: bool,
    /// El dock también en los demás monitores.
    pub all_monitors: bool,
    /// Miniaturas de las ventanas al dejar el cursor sobre una app.
    pub previews: bool,
    /// Un clic en el hueco junto al dock muestra el escritorio.
    pub show_desktop: bool,
    /// Iconos elegidos a mano: identificador de la app y archivo dentro de `iconos`.
    pub custom_icons: BTreeMap<String, String>,
    pub minimize_to_icon: bool,
    /// Con cuatro o más ventanas minimizadas, un solo icono con contador.
    pub group_minimized: bool,
    pub show_recents: bool,
    pub indicators: bool,
    /// Globos rojos de aviso sobre las apps.
    pub badges: bool,
    /// El nombre al pasar el cursor.
    pub labels: bool,
    pub bounce: bool,
    pub hide_taskbar: bool,
    /// Botón que abre el panel de widgets de Windows.
    pub widgets: bool,
    /// Botón con las apps que Windows deja a la vista en su bandeja. La otra se queda las ocultas.
    pub tray_shown: bool,
    /// La flecha con las ocultas. Si falta uno de los dos botones, el otro las lleva todas.
    pub tray_hidden: bool,
    pub trash: bool,
    pub task_view: bool,
    /// Botón que abre la Configuración de Windows, junto a los ajustes propios.
    pub win_settings: bool,
    /// Win + Tab abre la vista de tareas propia en vez de la de Windows.
    pub win_tab: bool,
    pub island: bool,
    /// Mirar de vez en cuando si hay una versión nueva. Nunca la instala sin pedirlo.
    pub auto_update: bool,
    pub pins: Vec<Pin>,
    pub recents: Vec<Pin>,
    /// Archivos sueltos, delante de las carpetas.
    pub files: Vec<String>,
    pub folders: Vec<String>,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            version: VERSION,
            position: Pos::Bottom,
            layout: Layout::Windows,
            theme: Theme::Glass,
            night: Night::Sunset,
            night_theme: Theme::Dark,
            night_from: 18 * 60 + 30,
            night_to: 6 * 60 + 30,
            place: None,
            night_now: false,
            size: NATIVE_SIZE,
            magnify: true,
            magnified: 84.0,
            opacity: OPACITY,
            glass_opacity: GLASS_OPACITY,
            tiles: Tiles::Square,
            match_island: true,
            autohide: false,
            smart_hide: false,
            all_monitors: true,
            previews: true,
            show_desktop: true,
            custom_icons: BTreeMap::new(),
            minimize_to_icon: false,
            group_minimized: true,
            show_recents: true,
            indicators: true,
            badges: true,
            labels: true,
            bounce: true,
            hide_taskbar: true,
            widgets: true,
            tray_shown: true,
            tray_hidden: true,
            trash: true,
            task_view: true,
            win_settings: true,
            win_tab: true,
            island: true,
            auto_update: true,
            pins: vec![],
            recents: vec![],
            files: vec![],
            folders: vec![],
        }
    }
}

pub fn base_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|p| p.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Copias de los iconos elegidos a mano.
pub fn icons_dir() -> PathBuf {
    base_dir().join("iconos")
}

/// La versión anterior de la app se llamaba de otra forma: su archivo pasa a tener el nombre nuevo.
const OLD_FILE: &str = "mue\u{6c}le.json";

impl Config {
    fn path() -> PathBuf {
        base_dir().join("istmora.json")
    }

    /// El dock puede esconderse: no reserva sitio en la pantalla.
    pub fn hides(&self) -> bool {
        self.autohide || self.smart_hide
    }

    /// El estilo que toca ahora: el de día o el de noche.
    pub fn shown(&self) -> Theme {
        if self.night_now { self.night_theme } else { self.theme }
    }

    pub fn load() -> Config {
        let old = base_dir().join(OLD_FILE);
        if old.exists() && !Self::path().exists() {
            let _ = std::fs::rename(old, Self::path());
        }
        if let Ok(s) = std::fs::read_to_string(Self::path()) {
            match serde_json::from_str::<Config>(&s) {
                Ok(mut c) => {
                    c.sanitize();
                    return c;
                }
                // No machacar un archivo editado a mano con un error de sintaxis.
                Err(_) => {
                    let _ = std::fs::copy(Self::path(), base_dir().join("istmora.json.bak"));
                }
            }
        }
        let mut c = Config::default();
        c.pins = vec![Pin::builtin(PinKind::Start), Pin::builtin(PinKind::Explorer)];
        c.pins.extend(crate::apps::import_taskbar_pins());
        if let Some(d) = crate::apps::downloads_dir() {
            c.folders.push(d);
        }
        c.save();
        c
    }

    /// Cambia el reparto y pone delante lo que cada uno lleva primero. Después se puede reordenar.
    pub fn set_layout(&mut self, l: Layout) {
        self.layout = l;
        let first = if l == Layout::Windows { PinKind::Start } else { PinKind::Explorer };
        if let Some(n) = self.pins.iter().position(|p| p.kind == first) {
            let p = self.pins.remove(n);
            self.pins.insert(0, p);
        }
    }

    fn sanitize(&mut self) {
        let f = |v: f32, d: f32| if v.is_finite() { v } else { d };
        self.size = f(self.size, NATIVE_SIZE).clamp(24.0, 96.0);
        self.magnified = f(self.magnified, 84.0).clamp(40.0, 144.0);
        self.opacity = f(self.opacity, OPACITY).clamp(0.05, 1.0);
        self.glass_opacity = f(self.glass_opacity, GLASS_OPACITY).clamp(0.05, 1.0);
        self.night_from %= 24 * 60;
        self.night_to %= 24 * 60;
        if !NIGHT_THEMES.contains(&self.night_theme) {
            self.night_theme = Theme::Dark;
        }
        self.place = self.place.filter(|p| p.0.abs() <= 90.0 && p.1.abs() <= 180.0);
        // Si la carpeta del dock se movió, los accesos directos copiados se movieron con ella.
        for p in self.pins.iter_mut().chain(self.recents.iter_mut()) {
            if p.target.contains("\\pins\\") && !std::path::Path::new(&p.target).exists() {
                if let Some(f) = std::path::Path::new(&p.target).file_name() {
                    let here = base_dir().join("pins").join(f);
                    if here.exists() {
                        p.target = here.to_string_lossy().into_owned();
                    }
                }
            }
        }
        self.pins.retain(|p| p.kind != PinKind::Retired);
        if self.version < 2 {
            self.size = NATIVE_SIZE;
        }
        if self.version < 3 {
            // Rediseño en módulos oscuros, con Inicio delante como en Windows.
            self.opacity = OPACITY;
            self.recents.retain(|p| !p.aumid.to_lowercase().starts_with("microsoft.windowsalarms_"));
            if let Some(n) = self.pins.iter().position(|p| p.kind == PinKind::Start) {
                let p = self.pins.remove(n);
                self.pins.insert(0, p);
            }
        }
        if self.version < 4 {
            self.theme = Theme::Glass;
        }
        if self.version < 6 {
            // Vuelve la zona de ventanas minimizadas.
            self.minimize_to_icon = false;
        }
        if self.version < 7 {
            self.set_layout(Layout::Windows);
        }
        if self.version < 8 {
            // La Configuración de Windows pasa a ser un botón de la derecha.
            self.pins.retain(|p| !p.aumid.eq_ignore_ascii_case(crate::apps::SETTINGS_ID));
            self.recents.retain(|p| !p.aumid.eq_ignore_ascii_case(crate::apps::SETTINGS_ID));
        }
        self.version = VERSION;
        for p in self.pins.iter_mut().filter(|p| p.kind != PinKind::App) {
            *p = Pin::builtin(p.kind);
        }
    }

    pub fn save(&self) {
        if let Ok(s) = serde_json::to_string_pretty(self) {
            let tmp = base_dir().join("istmora.json.tmp");
            if std::fs::write(&tmp, s).is_ok() {
                let _ = std::fs::rename(&tmp, Self::path());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migra_la_primera_version() {
        let old = r#"{"size":52.0,"magnified":90.0,"pins":[{"kind":"Finder","name":"Finder"},
            {"kind":"App","name":"X","target":"x.exe"},{"kind":"Launchpad","name":"Apps"},
            {"kind":"TaskView","name":"V"},{"kind":"Calendar","name":"C"},{"kind":"Clock","name":"R"}],"uniform_icons":true,"minimize_to_icon":true}"#;
        let mut c: Config = serde_json::from_str(old).unwrap();
        c.pins.push(crate::apps::settings_pin());
        c.sanitize();
        let names: Vec<_> = c.pins.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["Inicio", "Explorador de archivos", "X"]);
        assert_eq!((c.size, c.magnified, c.version, c.theme), (NATIVE_SIZE, 90.0, VERSION, Theme::Glass));
        // Al cambiar el reparto, cada uno pone delante lo suyo y el resto no se mueve.
        assert_eq!(c.layout, Layout::Windows);
        c.set_layout(Layout::Compact);
        assert_eq!(c.pins.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["Explorador de archivos", "Inicio", "X"]);
        // Ya migrado, un tamaño elegido a mano se respeta.
        assert!(!c.minimize_to_icon);
        c.minimize_to_icon = true;
        c.size = 60.0;
        c.theme = Theme::Light;
        assert_eq!((c.night, c.shown()), (Night::Sunset, Theme::Light));
        c.night_now = true;
        assert_eq!(c.shown(), Theme::Dark);
        let mut c: Config = serde_json::from_str(&serde_json::to_string(&c).unwrap()).unwrap();
        c.sanitize();
        assert_eq!((c.size, c.pins.len(), c.theme, c.minimize_to_icon), (60.0, 3, Theme::Light, true));
        assert_eq!((c.layout, c.pins[0].kind), (Layout::Compact, PinKind::Explorer));
    }
}