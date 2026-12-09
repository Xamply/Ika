//! Servidores: the featured carousel, the search bar and the Descubrir / Tus servidores panels,
//! with the dialogs to add and publish a server. Ported from `src/sections/servers.js` and the
//! .server-* rules of the WebView2 launcher (1.5.x).

pub mod data;
mod ui;

use data::{Server, Status};
use egui::{Rect, TextureHandle};
use std::collections::{HashMap, HashSet};
use std::sync::mpsc;
use std::time::{Duration, Instant};
use winit::event_loop::EventLoopProxy;

/// The pictures of the section (the files of public/ and public/servers/ in WebView2).
const ASSETS: [(&str, &[u8]); 6] = [
    ("/creta.png", include_bytes!("servidores/assets/creta.webp")),
    ("/logocret-420.webp", include_bytes!("servidores/assets/logocret-420.webp")),
    ("/servers/community-hero.webp", include_bytes!("servidores/assets/community-hero.webp")),
    ("/servers/tickhosting-banner.webp", include_bytes!("servidores/assets/tickhosting-banner.webp")),
    ("/servers/tickhosting-side.webp", include_bytes!("servidores/assets/tickhosting-side.webp")),
    ("/servers/tickhosting-side-blur.webp", include_bytes!("servidores/assets/tickhosting-side-blur.webp")),
];

/// The carousel's cards, in their first order (hosting on the left, Cretania in the centre).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Card {
    Hosting,
    Hero,
    Join,
    Create,
    Survival,
    Minigames,
    Community,
}

impl Card {
    const ALL: [Card; 7] = [Card::Hosting, Card::Hero, Card::Join, Card::Create, Card::Survival, Card::Minigames, Card::Community];
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Focus {
    Both,
    Discover,
    Owned,
}

/// What is selected: a server of a panel, an empty slot, or nothing.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Selection {
    None,
    Server(usize),
    Empty(u8, usize),
}

pub(crate) enum Modal {
    Editor { create: bool, name: String, address: String, description: String, category: usize, error: String, focus: bool },
    Publish { target: Option<usize>, visible: bool, error: String },
}

pub struct Servidores {
    wake: EventLoopProxy<()>,
    pub active: bool,
    pub slide_offset: f32,
    pub opacity: f32,
    reduced_motion: bool,
    epoch: Instant,
    last_frame: Instant,
    next_frame: Instant,

    pub(crate) servers: Vec<Server>,
    native: bool,

    pub(crate) status: Status,
    pub(crate) status_stale: bool,
    status_tx: mpsc::Sender<Status>,
    status_rx: mpsc::Receiver<Status>,
    status_pending: bool,
    status_at: Option<Instant>,

    img_tx: mpsc::Sender<(String, Option<image::RgbaImage>)>,
    img_rx: mpsc::Receiver<(String, Option<image::RgbaImage>)>,
    img_pending: HashSet<String>,
    pub(crate) textures: HashMap<String, Option<TextureHandle>>,

    pub(crate) order: Vec<Card>,
    pub(crate) auto_from: Instant,
    pub(crate) settle: Option<(Instant, f32)>,
    pub(crate) showcase_hovered: bool,
    pub(crate) showcase_selected: bool,

    pub(crate) selected: Selection,
    pub(crate) query: String,
    pub(crate) focus: Focus,
    pub(crate) scroll: f32,
    pub(crate) scroll_target: f32,
    pub(crate) scroll_max: f32,

    pub(crate) modal: Option<Modal>,
    pub(crate) notice: Option<(String, Instant)>,
    pub(crate) hit: Vec<Rect>,
    pub(crate) modal_open: bool,
}

const AUTO: Duration = Duration::from_millis(3000);

impl Servidores {
    pub fn new(wake: EventLoopProxy<()>, reduced_motion: bool) -> Self {
        let (status_tx, status_rx) = mpsc::channel();
        let (img_tx, img_rx) = mpsc::channel();
        let (servers, native) = data::load(None);
        let now = Instant::now();
        Self {
            wake,
            active: false,
            slide_offset: 0.0,
            opacity: 1.0,
            reduced_motion,
            epoch: now,
            last_frame: now,
            next_frame: now,
            servers,
            native,
            status: Status::default(),
            status_stale: true,
            status_tx,
            status_rx,
            status_pending: false,
            status_at: None,
            img_tx,
            img_rx,
            img_pending: HashSet::new(),
            textures: HashMap::new(),
            order: Card::ALL.to_vec(),
            auto_from: now,
            settle: None,
            showcase_hovered: false,
            showcase_selected: false,
            selected: Selection::None,
            query: String::new(),
            focus: Focus::Both,
            scroll: 0.0,
            scroll_target: 0.0,
            scroll_max: 0.0,
            modal: None,
            notice: None,
            hit: Vec::new(),
            modal_open: false,
        }
    }

    /// `ika_server_catalog` of the WebView2 profile, while there is no native list yet.
    pub fn import_webview(&mut self, catalog: Option<&str>) {
        if !self.native && catalog.is_some() {
            self.servers = data::load(catalog).0;
            self.selected = Selection::None;
        }
    }

    pub(crate) fn persist(&mut self, next: Vec<Server>) -> bool {
        match data::save(&next) {
            Ok(()) => {
                self.servers = next;
                self.native = true;
                true
            }
            Err(_) => false,
        }
    }

    pub(crate) fn notify(&mut self, msg: impl Into<String>) {
        self.notice = Some((msg.into(), Instant::now()));
    }

    pub fn set_active(&mut self, active: bool, now: Instant) -> bool {
        if self.active == active {
            return false;
        }
        self.active = active;
        if active {
            self.last_frame = now;
            self.auto_from = now;
            self.request_status(now);
        } else {
            self.modal = None;
            self.showcase_hovered = false;
        }
        true
    }

    fn request_status(&mut self, now: Instant) {
        if self.status_pending {
            return;
        }
        self.status_pending = true;
        self.status_at = Some(now);
        let tx = self.status_tx.clone();
        let wake = self.wake.clone();
        std::thread::spawn(move || {
            let _ = tx.send(data::cretania_status());
            let _ = wake.send_event(());
        });
    }

    /// Images: the launcher's own files, else a data URL saved with a server card.
    pub(crate) fn texture(&mut self, key: &str) -> Option<&TextureHandle> {
        if key.is_empty() {
            return None;
        }
        if !self.textures.contains_key(key) && self.img_pending.insert(key.to_owned()) {
            let owned = key.to_owned();
            let bytes: Option<Vec<u8>> = ASSETS.iter().find(|(k, _)| *k == key).map(|(_, b)| b.to_vec());
            let tx = self.img_tx.clone();
            let wake = self.wake.clone();
            std::thread::spawn(move || {
                let bytes = bytes.or_else(|| {
                    use base64::Engine;
                    let (_, b64) = owned.split_once(";base64,")?;
                    base64::engine::general_purpose::STANDARD.decode(b64).ok()
                });
                let img = bytes.and_then(|b| image::load_from_memory(&b).ok()).map(|i| {
                    let i = if i.width() > 2048 || i.height() > 2048 { i.thumbnail(2048, 2048) } else { i };
                    i.to_rgba8()
                });
                let _ = tx.send((owned, img));
                let _ = wake.send_event(());
            });
        }
        self.textures.get(key).and_then(Option::as_ref)
    }

    pub fn poll(&mut self, ctx: &egui::Context, now: Instant) -> bool {
        let mut changed = false;
        while let Ok(status) = self.status_rx.try_recv() {
            self.status_pending = false;
            if let Some(s) = status.seconds_played {
                self.status.seconds_played = Some(s);
            }
            if status.complete().is_some() {
                let played = self.status.seconds_played;
                self.status = Status { seconds_played: played, ..status };
                self.status_stale = false;
            } else {
                self.status_stale = true;
            }
            changed = true;
        }
        while let Ok((key, img)) = self.img_rx.try_recv() {
            self.img_pending.remove(&key);
            let tex = img.map(|rgba| {
                let ci = egui::ColorImage::from_rgba_unmultiplied([rgba.width() as usize, rgba.height() as usize], rgba.as_raw());
                ctx.load_texture(format!("srv-{}", key.len().wrapping_mul(31).wrapping_add(key.bytes().map(usize::from).sum::<usize>())), ci, egui::TextureOptions::LINEAR)
            });
            self.textures.insert(key, tex);
            changed = true;
        }
        if !self.active {
            return changed;
        }
        let refresh = if self.status_stale { Duration::from_secs(5) } else { Duration::from_secs(60) };
        if !self.status_pending && self.status_at.is_none_or(|t| now.saturating_duration_since(t) >= refresh) {
            self.request_status(now);
        }
        if self.auto_running() && now.saturating_duration_since(self.auto_from) >= AUTO {
            self.shift(1, now);
            changed = true;
        }
        if self.notice.as_ref().is_some_and(|(_, t)| now.saturating_duration_since(*t) > Duration::from_millis(2600)) {
            self.notice = None;
            changed = true;
        }
        // the progress bar, the arrows' ring and the featured pills move on a 30 fps clock
        if now >= self.next_frame {
            self.next_frame = now + Duration::from_millis(if self.reduced_motion { 500 } else { 33 });
            changed = true;
        }
        changed
    }

    pub(crate) fn auto_running(&self) -> bool {
        self.active && !self.showcase_hovered && self.modal.is_none() && !self.showcase_selected
    }

    /// +1 moves the next card to the centre (the right arrow), -1 the previous one.
    pub(crate) fn shift(&mut self, dir: i32, now: Instant) {
        if dir > 0 {
            self.order.rotate_left(1);
        } else {
            self.order.rotate_right(1);
        }
        self.showcase_selected = false;
        self.auto_from = now;
        if !self.reduced_motion {
            self.settle = Some((now, if dir > 0 { 14.0 } else { -14.0 }));
        }
    }

    pub fn deadline(&self) -> Option<Instant> {
        if !self.active {
            return None;
        }
        let refresh = if self.status_stale { Duration::from_secs(5) } else { Duration::from_secs(60) };
        [
            Some(self.next_frame),
            self.auto_running().then_some(self.auto_from + AUTO),
            self.status_at.filter(|_| !self.status_pending).map(|t| t + refresh),
            self.notice.as_ref().map(|(_, t)| *t + Duration::from_millis(2600)),
        ]
        .into_iter()
        .flatten()
        .min()
    }

    pub fn covers(&self, p: egui::Pos2) -> bool {
        self.active && (self.modal_open || self.hit.iter().any(|r| r.contains(p)))
    }

    pub fn wants_keyboard(&self) -> bool {
        self.modal.is_some()
    }

    pub fn release_caches(&mut self) -> bool {
        let had = !self.textures.is_empty() || !self.img_pending.is_empty();
        if !had {
            return false;
        }
        self.textures.clear();
        self.textures.shrink_to_fit();
        self.img_pending.clear();
        self.img_pending.shrink_to_fit();
        crate::resident_memory::collect_heap();
        true
    }

    pub fn preserve_textures(&self) -> Vec<egui::TextureId> {
        if !self.active {
            return Vec::new();
        }
        self.textures.values().flatten().map(TextureHandle::id).collect()
    }
}
