use super::storage;
use base64::Engine;
use image::RgbaImage;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, fs, path::Path};

const STORE_FILE: &str = "capes.json";

pub(in crate::profile) struct OfficialCape {
    pub id: &'static str,
    pub name: &'static str,
    pub category: &'static str,
    pub png: &'static [u8],
}

pub(in crate::profile) const OFFICIAL_CAPES: &[OfficialCape] = &[
    OfficialCape { id: "pan", name: "The Pan", category: "Comunidad", png: include_bytes!("capes/pan.png") },
    OfficialCape { id: "migrator", name: "Migrator", category: "Especiales", png: include_bytes!("capes/migrator.png") },
    OfficialCape { id: "vanilla", name: "Vanilla", category: "Especiales", png: include_bytes!("capes/vanilla.png") },
    OfficialCape { id: "cherry_blossom", name: "Cherry Blossom", category: "Eventos", png: include_bytes!("capes/cherry_blossom.png") },
    OfficialCape { id: "15th_anniversary", name: "15th Anniversary", category: "Eventos", png: include_bytes!("capes/15th_anniversary.png") },
    OfficialCape { id: "purple_heart", name: "Purple Heart", category: "Eventos", png: include_bytes!("capes/purple_heart.png") },
    OfficialCape { id: "followers", name: "Follower's", category: "Eventos", png: include_bytes!("capes/followers.png") },
    OfficialCape { id: "mcc_15th", name: "MCC 15th Year", category: "Eventos", png: include_bytes!("capes/mcc_15th.png") },
    OfficialCape { id: "mojang_office", name: "Mojang Office", category: "Eventos", png: include_bytes!("capes/mojang_office.png") },
    OfficialCape { id: "home", name: "Home", category: "Eventos", png: include_bytes!("capes/home.png") },
    OfficialCape { id: "menace", name: "Menace", category: "Eventos", png: include_bytes!("capes/menace.png") },
    OfficialCape { id: "yearn", name: "Yearn", category: "Eventos", png: include_bytes!("capes/yearn.png") },
    OfficialCape { id: "common", name: "Common", category: "Comunidad", png: include_bytes!("capes/common.png") },
    OfficialCape { id: "copper", name: "Copper", category: "Eventos", png: include_bytes!("capes/copper.png") },
    OfficialCape { id: "zombie_horse", name: "Zombie Horse", category: "Eventos", png: include_bytes!("capes/zombie_horse.png") },
    OfficialCape { id: "experience", name: "Experience", category: "Eventos", png: include_bytes!("capes/experience.png") },
    OfficialCape { id: "founders", name: "Founder's", category: "Eventos", png: include_bytes!("capes/founders.png") },
    OfficialCape { id: "progress_pride", name: "Progress Pride", category: "Especiales", png: include_bytes!("capes/progress_pride.png") },
    OfficialCape { id: "minecon_2011", name: "MINECON 2011", category: "MINECON", png: include_bytes!("capes/minecon_2011.png") },
    OfficialCape { id: "minecon_2012", name: "MINECON 2012", category: "MINECON", png: include_bytes!("capes/minecon_2012.png") },
    OfficialCape { id: "minecon_2013", name: "MINECON 2013", category: "MINECON", png: include_bytes!("capes/minecon_2013.png") },
    OfficialCape { id: "minecon_2015", name: "MINECON 2015", category: "MINECON", png: include_bytes!("capes/minecon_2015.png") },
    OfficialCape { id: "minecon_2016", name: "MINECON 2016", category: "MINECON", png: include_bytes!("capes/minecon_2016.png") },
    OfficialCape { id: "mojang", name: "Mojang", category: "Mojang", png: include_bytes!("capes/mojang.png") },
    OfficialCape { id: "mojang_studios", name: "Mojang Studios", category: "Mojang", png: include_bytes!("capes/mojang_studios.png") },
    OfficialCape { id: "mojang_classic", name: "Mojang Classic", category: "Mojang", png: include_bytes!("capes/mojang_classic.png") },
    OfficialCape { id: "translator", name: "Translator", category: "Comunidad", png: include_bytes!("capes/translator.png") },
    OfficialCape { id: "cobalt", name: "Cobalt", category: "Especiales", png: include_bytes!("capes/cobalt.png") },
    OfficialCape { id: "millionth_customer", name: "Millionth", category: "Especiales", png: include_bytes!("capes/millionth_customer.png") },
    OfficialCape { id: "bacon", name: "Bacon", category: "Especiales", png: include_bytes!("capes/bacon.png") },
    OfficialCape { id: "prismarine", name: "Prismarine", category: "Especiales", png: include_bytes!("capes/prismarine.png") },
    OfficialCape { id: "turtle", name: "Turtle", category: "Especiales", png: include_bytes!("capes/turtle.png") },
    OfficialCape { id: "birthday", name: "Birthday", category: "Especiales", png: include_bytes!("capes/birthday.png") },
    OfficialCape { id: "valentine", name: "Valentine", category: "Especiales", png: include_bytes!("capes/valentine.png") },
    OfficialCape { id: "hero", name: "Hero", category: "Especiales", png: include_bytes!("capes/hero.png") },
    OfficialCape { id: "twisted", name: "Twisted", category: "Especiales", png: include_bytes!("capes/twisted.png") },
    OfficialCape { id: "snow_golem", name: "Snow Golem", category: "Especiales", png: include_bytes!("capes/snow_golem.png") },
    OfficialCape { id: "moonlight_trail", name: "Moonlight Trail", category: "Especiales", png: include_bytes!("capes/moonlight_trail.png") },
    OfficialCape { id: "crafter", name: "Crafter", category: "Especiales", png: include_bytes!("capes/crafter.png") },
    OfficialCape { id: "builder", name: "Builder", category: "Especiales", png: include_bytes!("capes/builder.png") },
    OfficialCape { id: "aurora", name: "Aurora", category: "Especiales", png: include_bytes!("capes/aurora.png") },
];

#[derive(Clone, Deserialize, Serialize)]
pub(in crate::profile) struct CustomCape {
    pub id: String,
    pub name: String,
    pub data_url: String,
}

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub(in crate::profile) struct CapeStore {
    pub selected: BTreeMap<String, String>,
    pub custom: BTreeMap<String, Vec<CustomCape>>,
}

impl CapeStore {
    pub fn load() -> Self {
        fs::read(storage::native_dir().join(STORE_FILE))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) -> Result<(), String> {
        let data = serde_json::to_vec(self).map_err(|e| e.to_string())?;
        storage::save_native(STORE_FILE, &data)
    }

    pub fn selected_id(&self, username: &str) -> Option<&str> {
        if username.is_empty() {
            return None;
        }
        self.selected
            .get(&username.to_ascii_lowercase())
            .map(String::as_str)
            .filter(|s| !s.is_empty())
    }

    pub fn active_png(&self, username: &str) -> Option<Vec<u8>> {
        let sel = self.selected_id(username)?;
        if let Some(id) = sel.strip_prefix("official:") {
            return OFFICIAL_CAPES
                .iter()
                .find(|c| c.id == id)
                .map(|c| c.png.to_vec());
        }
        if let Some(id) = sel.strip_prefix("custom:") {
            let key = username.to_ascii_lowercase();
            let data_url = self
                .custom
                .get(&key)
                .and_then(|list| list.iter().find(|c| c.id == id))
                .map(|c| c.data_url.as_str())?;
            return storage::data_url(data_url, 512 * 1024);
        }
        None
    }

    pub fn decode_active(&self, username: &str) -> Option<RgbaImage> {
        let png = self.active_png(username)?;
        storage::rgba(&png, 1024)
    }
}

/// Active cape PNG bytes (`64x32`) for the given player account, used by `skin_server`.
pub fn active_cape_png(username: &str) -> Option<Vec<u8>> {
    CapeStore::load().active_png(username)
}

pub(in crate::profile) fn read_cape_file(path: &Path) -> Option<CustomCape> {
    if path.metadata().ok()?.len() > 512 * 1024 {
        return None;
    }
    let png = fs::read(path).ok()?;
    if !png.starts_with(b"\x89PNG\r\n\x1a\n") {
        return None;
    }
    let (w, h) = storage::rgba(&png, 1024)?.dimensions();
    if !(w >= 64 && w % 64 == 0 && h == w / 2) {
        return None;
    }
    let name: String = path
        .file_stem()?
        .to_string_lossy()
        .chars()
        .take(32)
        .collect();
    let id = format!("cape-{:x}", Sha256::digest(&png));
    let data_url = format!(
        "data:image/png;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(&png)
    );
    Some(CustomCape { id, name, data_url })
}

pub(in crate::profile) fn cape_face_preview(png: &[u8]) -> Option<RgbaImage> {
    let img = storage::rgba(png, 1024)?;
    let s = (img.width() / 64).max(1);
    let w = 10 * s;
    let h = 16 * s;
    let mut out = RgbaImage::new(w, h);
    for y in 0..h {
        for x in 0..w {
            out.put_pixel(x, y, *img.get_pixel(s + x, s + y));
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_official_capes_are_valid_64x32_pngs() {
        assert!(OFFICIAL_CAPES.len() >= 40);
        for cape in OFFICIAL_CAPES {
            assert!(cape.png.starts_with(b"\x89PNG\r\n\x1a\n"), "{}", cape.id);
            let img = storage::rgba(cape.png, 256).expect(cape.id);
            assert_eq!(img.dimensions(), (64, 32), "{}", cape.id);
            assert!(cape_face_preview(cape.png).is_some(), "{}", cape.id);
        }
    }
}
