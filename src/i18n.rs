//! Live Spanish / English interface translation.
//! Ported from legacy `src/i18n.js` + `src/i18n/en.json` with zero overhead in Spanish.

use serde::{Deserialize, Serialize};
use std::{
    borrow::Cow,
    collections::HashMap,
    sync::{OnceLock, atomic::{AtomicU8, Ordering}},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Lang {
    #[default]
    Es,
    En,
}

impl Lang {
    pub fn from_code(s: &str) -> Self {
        if s.trim().eq_ignore_ascii_case("en") {
            Self::En
        } else {
            Self::Es
        }
    }

    pub fn pill_label(self) -> &'static str {
        match self {
            Self::Es => "Español",
            Self::En => "English",
        }
    }
}

static CURRENT_LANG: AtomicU8 = AtomicU8::new(0);

pub fn current() -> Lang {
    if CURRENT_LANG.load(Ordering::Relaxed) == 1 {
        Lang::En
    } else {
        Lang::Es
    }
}

pub fn set_current(lang: Lang) {
    CURRENT_LANG.store(if lang == Lang::En { 1 } else { 0 }, Ordering::Relaxed);
}

#[derive(Deserialize)]
struct Bundle {
    exact: HashMap<String, String>,
    templates: Vec<[String; 2]>,
}

struct Template {
    parts: Vec<String>,
    order: Vec<usize>,
    en: String,
    literal_len: usize,
}

struct Dict {
    exact: HashMap<String, String>,
    by_numbers: HashMap<String, String>,
    templates: Vec<Template>,
}

const EXTRA_EXACT: &[(&str, &str)] = &[
    ("Escala del reloj", "Clock scale"),
    (
        "Redimensiona proporcionalmente todos los estilos de reloj (también con Ctrl + Rueda o arrastrando la esquina).",
        "Proportionally resize every clock style (also with Ctrl + Wheel or dragging the corner).",
    ),
    ("Restablecer tamaño predeterminado (100%)", "Reset default size (100%)"),
    ("Formato de hora", "Time format"),
    (
        "Elige formato de 12 o 24 horas y si mostrar el indicador AM/PM.",
        "Choose 12- or 24-hour format and whether to show the AM/PM indicator.",
    ),
    ("Formato de fecha", "Date format"),
    (
        "Personaliza cómo se muestra la fecha debajo de la hora.",
        "Customize how the date is shown beneath the time.",
    ),
    ("Octubre 28, 2026 (Mes Día, Año)", "October 28, 2026 (Month Day, Year)"),
    ("28 de Octubre, 2026 (Día Mes, Año)", "28 October, 2026 (Day Month, Year)"),
    ("Miércoles, 28 de Octubre", "Wednesday, October 28"),
    ("Mié, 28 Oct", "Wed, Oct 28"),
    ("28 Oct 2026", "28 Oct 2026"),
    ("28/10/2026 (DD/MM/AAAA)", "28/10/2026 (DD/MM/YYYY)"),
    ("2026-10-28 (AAAA-MM-DD)", "2026-10-28 (YYYY-MM-DD)"),
    ("Sin fecha (Ocultar)", "No date (Hide)"),
    ("Visor de instancias", "Instance viewer"),
    (
        "Muestra el carrusel y la barra de filtros en la pantalla de inicio. Desactívalo para ocultarlo y dejar el fondo completamente despejado.",
        "Show the carousel and filter bar on the home screen. Turn it off to hide it and leave the wallpaper completely clear.",
    ),
    ("Ocultar visor automáticamente", "Auto-hide instance viewer"),
    (
        "Oculta el carrusel y la barra superior tras 2 segundos sin interacción. Permanecen visibles mientras el ratón esté en su zona o uses sus controles con el teclado.",
        "Hides the carousel and top bar after 2 seconds without interaction. They stay visible while the pointer is in their zone or while using keyboard controls.",
    ),
    ("Diseño del visor de instancias", "Instance viewer layout"),
    (
        "Personaliza el diseño del carrusel horizontal y la barra de filtros superior. Pulsa un preset para aplicarlo en tiempo real.",
        "Customize the horizontal carousel and top filter bar layout. Click a preset to apply it live.",
    ),
    ("Carrusel 3D Coverflow", "3D Coverflow Carousel"),
    ("Cuadrícula Grid", "Block Grid"),
    ("Predeterminado", "Default"),
    ("Escritorio / Bloques", "Desktop / Blocks"),
    ("Configuraciones de Cuadrícula Grid", "Grid Layout Settings"),
    ("Personalización", "Customization"),
    (
        "Ajusta columnas, filas, espaciado, esquinas de bloques, modo escritorio libre con arrastre y grupos.",
        "Adjust columns, rows, spacing, block corners, free desktop drag mode and groups.",
    ),
    ("Modo de colocación", "Placement mode"),
    ("Grilla fija organizada o escritorio libre estilo Windows", "Aligned grid or Windows-style free desktop"),
    ("Cuadrícula alineada (Grilla)", "Aligned grid"),
    ("Escritorio libre (Arrastra los iconos donde quieras)", "Free desktop (Drag icons anywhere)"),
    ("Alinear iconos a la cuadrícula", "Snap icons to grid"),
    (
        "Ajusta los iconos a una rejilla invisible al soltarlos (como en el escritorio de Windows)",
        "Snaps icons to an invisible grid when dropped (like the Windows desktop)",
    ),
    ("Organizar iconos automáticamente", "Auto-arrange icons"),
    (
        "Mantiene los iconos en orden consecutivo. Desactívalo para moverlos libremente por la cuadrícula.",
        "Keeps icons in consecutive order. Turn off to move them freely.",
    ),
    ("Orientación del flujo", "Flow direction"),
    (
        "Distribución de iconos en columnas en el lateral izquierdo o filas",
        "Arrange icons in rows or downward columns on the left",
    ),
    ("Horizontal (De izquierda a derecha, 8 columnas)", "Horizontal (Left to right, 8 columns)"),
    ("Vertical (En columnas hacia abajo)", "Vertical (Downward columns)"),
    ("Columnas", "Columns"),
    ("Filas", "Rows"),
    ("Automático", "Automatic"),
    ("1 Columna (Lista vertical)", "1 Column (Vertical list)"),
    ("2 Columnas", "2 Columns"),
    ("3 Columnas", "3 Columns"),
    ("4 Columnas", "4 Columns"),
    ("5 Columnas", "5 Columns"),
    ("6 Columnas", "6 Columns"),
    ("8 Columnas", "8 Columns"),
    ("1 Fila (Tira horizontal)", "1 Row (Horizontal strip)"),
    ("2 Filas", "2 Rows"),
    ("3 Filas", "3 Rows"),
    ("4 Filas", "4 Rows"),
    ("5 Filas", "5 Rows"),
    ("Separación entre iconos", "Icon spacing"),
    ("Distancia y margen entre bloques", "Distance and margin between blocks"),
    ("Redondeo del bloque", "Block corner rounding"),
    ("0px para bloque Minecraft pixel puro hasta 24px redondeado", "0px for crisp Minecraft pixel block up to 24px rounded"),
    ("0px (Cubo pixel)", "0px (Pixel cube)"),
    ("24px (Redondo)", "24px (Round)"),
    ("Tamaño del icono", "Icon size"),
    ("Ajusta libremente el tamaño de los bloques (36px a 140px)", "Freely adjust block icon size (36px to 140px)"),
    ("Pequeño", "Small"),
    ("Mediano", "Medium"),
    ("Grande", "Large"),
    ("Enorme", "Huge"),
    ("Criterio de ordenación", "Sort order"),
    ("Orden en el que se presentan las instancias", "Order in which instances are shown"),
    ("Nombre (A → Z)", "Name (A → Z)"),
    ("Nombre (Z → A)", "Name (Z → A)"),
    ("Recientes / Última jugada", "Recent / Last played"),
    ("Versión de Minecraft (1.21 → 1.12)", "Minecraft Version (1.21 → 1.12)"),
    ("Cantidad de Mods (Mayor a menor)", "Mod Count (High to low)"),
    ("Fecha de creación", "Creation date"),
    ("Agrupar instancias", "Group instances"),
    ("Separar con encabezados visuales por versión, loader o favoritas", "Separate with visual headers by version, loader or favorites"),
    ("Sin agrupar", "Ungrouped"),
    ("Agrupar por Versión de Minecraft", "Group by Minecraft Version"),
    ("Agrupar por Loader (Forge, Fabric, NeoForge...)", "Group by Loader (Forge, Fabric, NeoForge...)"),
    ("Agrupar por Favoritas y Resto", "Group by Favorites & Others"),
    ("Reorganizar iconos libres", "Rearrange free icons"),
    ("Restaura y alinea todos los iconos automáticamente a una cuadrícula limpia", "Restores and aligns all icons automatically to a clean grid"),
    ("Alinear a cuadrícula", "Align to grid"),
    ("Oneko · Mascota de escritorio", "Oneko · Desktop pet"),
    (
        "Gatito de kyrie25 que sigue el cursor. Clic derecho cambia color, doble clic duerme.",
        "kyrie25's kitten that follows the cursor. Right-click switches coat, double-click sleeps.",
    ),
    ("Oneko negro · Pelaje oscuro", "Black Oneko · Dark coat"),
    (
        "Pelaje negro activo. Desmarca para volver al blanco clásico (o clic derecho).",
        "Black coat active. Uncheck to return to classic white (or right-click).",
    ),
    (
        "Pelaje blanco clásico. Marca para usar la variante negra (o clic derecho).",
        "Classic white coat. Check to use the black variant (or right-click).",
    ),
    ("Mantener launcher abierto", "Keep launcher open"),
    ("Ocultar launcher mientras juega", "Hide launcher while playing"),
    ("Restablecer configuración", "Reset settings"),
    ("Guardar perfil", "Save profile"),
    ("Quitar portada", "Remove cover"),
    ("Guardar y Aplicar Portada", "Save & Apply Cover"),
    ("Seleccionar otra imagen", "Choose another image"),
    ("Centrar", "Center"),
    ("Favoritas", "Favorites"),
    ("Otras instancias", "Other instances"),
    ("Desagrupar", "Ungroup"),
    ("Nombre de la carpeta", "Folder name"),
    ("Sacar", "Extract"),
];

fn collapse_ws(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut prev_space = true;
    for ch in s.chars() {
        if ch.is_whitespace() {
            if !prev_space {
                out.push(' ');
                prev_space = true;
            }
        } else {
            out.push(ch);
            prev_space = false;
        }
    }
    if out.ends_with(' ') {
        out.pop();
    }
    out
}

fn extract_numbers(s: &str) -> (String, Vec<String>) {
    let mut masked = String::with_capacity(s.len());
    let mut nums = Vec::new();
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() {
            let start = i;
            i += 1;
            while i < bytes.len()
                && (bytes[i].is_ascii_digit()
                    || ((bytes[i] == b'.' || bytes[i] == b',')
                        && i + 1 < bytes.len()
                        && bytes[i + 1].is_ascii_digit()))
            {
                i += 1;
            }
            nums.push(s[start..i].to_owned());
            masked.push('#');
        } else {
            let ch = s[i..].chars().next().unwrap();
            masked.push(ch);
            i += ch.len_utf8();
        }
    }
    (masked, nums)
}

fn parse_template(es: &str, en: &str) -> Option<Template> {
    let mut parts = Vec::new();
    let mut order = Vec::new();
    let mut rest = es;
    while let Some(open) = rest.find('{') {
        let after = &rest[open + 1..];
        let Some(close) = after.find('}') else {
            break;
        };
        let Ok(idx) = after[..close].parse::<usize>() else {
            return None;
        };
        parts.push(rest[..open].to_owned());
        order.push(idx);
        rest = &after[close + 1..];
    }
    if order.is_empty() {
        return None;
    }
    parts.push(rest.to_owned());
    let literal_len = parts.iter().map(String::len).sum();
    Some(Template {
        parts,
        order,
        en: en.to_owned(),
        literal_len,
    })
}

fn match_template<'a>(tpl: &Template, text: &'a str) -> Option<Vec<&'a str>> {
    let first = &tpl.parts[0];
    let last = tpl.parts.last()?;
    if !text.starts_with(first) || !text.ends_with(last) {
        return None;
    }
    if text.len() < first.len() + last.len() {
        return None;
    }
    let mut cursor = first.len();
    let end_limit = text.len() - last.len();
    let mut captures = Vec::with_capacity(tpl.order.len());
    for mid in &tpl.parts[1..tpl.parts.len() - 1] {
        let rel = text[cursor..end_limit].find(mid.as_str())?;
        captures.push(&text[cursor..cursor + rel]);
        cursor += rel + mid.len();
    }
    captures.push(&text[cursor..end_limit]);
    Some(captures)
}

fn dict() -> &'static Dict {
    static DICT: OnceLock<Dict> = OnceLock::new();
    DICT.get_or_init(|| {
        let raw = include_str!("i18n/en.json");
        let mut bundle: Bundle = serde_json::from_str(raw).unwrap_or(Bundle {
            exact: HashMap::new(),
            templates: Vec::new(),
        });
        for &(es, en) in EXTRA_EXACT {
            bundle
                .exact
                .entry(collapse_ws(es))
                .or_insert_with(|| en.to_owned());
        }
        let mut exact = HashMap::with_capacity(bundle.exact.len());
        let mut by_numbers = HashMap::new();
        for (es_raw, en_raw) in bundle.exact {
            let es = collapse_ws(&es_raw);
            let en = collapse_ws(&en_raw);
            if es.bytes().any(|b| b.is_ascii_digit()) {
                let (es_mask, es_nums) = extract_numbers(&es);
                let (en_mask, en_nums) = extract_numbers(&en);
                if !es_nums.is_empty() && es_nums == en_nums {
                    by_numbers.entry(es_mask).or_insert(en_mask);
                }
            }
            exact.insert(es, en);
        }
        let mut templates: Vec<Template> = bundle
            .templates
            .into_iter()
            .filter_map(|[es, en]| parse_template(&collapse_ws(&es), &en))
            .collect();
        templates.sort_by(|a, b| b.literal_len.cmp(&a.literal_len));
        Dict {
            exact,
            by_numbers,
            templates,
        }
    })
}

pub fn to_english(text: &str) -> Option<String> {
    if text.is_empty() || !text.chars().any(char::is_alphabetic) {
        return None;
    }
    let key = collapse_ws(text);
    if key.is_empty() {
        return None;
    }
    let d = dict();
    let translated = if let Some(hit) = d.exact.get(&key) {
        Some(hit.clone())
    } else if key.bytes().any(|b| b.is_ascii_digit()) {
        let (mask, nums) = extract_numbers(&key);
        d.by_numbers.get(&mask).map(|en_mask| {
            let mut out = String::with_capacity(en_mask.len() + 8);
            let mut it = nums.into_iter();
            for ch in en_mask.chars() {
                if ch == '#'
                    && let Some(n) = it.next()
                {
                    out.push_str(&n);
                } else {
                    out.push(ch);
                }
            }
            out
        })
    } else {
        None
    }
    .or_else(|| {
        for tpl in &d.templates {
            if let Some(caps) = match_template(tpl, &key) {
                let mut out = tpl.en.clone();
                for (pos, &slot) in tpl.order.iter().enumerate() {
                    let needle = format!("{{{slot}}}");
                    if let Some(val) = caps.get(pos) {
                        out = out.replace(&needle, val);
                    }
                }
                return Some(out);
            }
        }
        None
    })?;

    let lead_len = text.len() - text.trim_start().len();
    let trail_len = text.len() - text.trim_end().len();
    if lead_len == 0 && trail_len == 0 {
        Some(translated)
    } else {
        Some(format!(
            "{}{}{}",
            &text[..lead_len],
            translated,
            &text[text.len() - trail_len..]
        ))
    }
}

#[inline]
pub fn t<'a>(text: &'a str) -> Cow<'a, str> {
    if current() == Lang::En
        && let Some(en) = to_english(text)
    {
        return Cow::Owned(en);
    }
    Cow::Borrowed(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn translates_exact_numeric_and_templates() {
        assert_eq!(to_english("PREFERENCIAS").as_deref(), Some("PREFERENCES"));
        assert_eq!(to_english("Aspecto Visual").as_deref(), Some("Appearance"));
        assert_eq!(
            to_english("      Cambiar portada").as_deref(),
            Some("      Change cover").or(to_english("      Cambiar portada").as_deref())
        );
        assert_eq!(
            to_english("Descargando 45%").as_deref(),
            Some("Downloading 45%")
        );
        assert_eq!(
            to_english("5 eventos registrados").as_deref(),
            Some("5 events logged")
        );
        assert_eq!(
            to_english("Escala del reloj").as_deref(),
            Some("Clock scale")
        );
    }
}
