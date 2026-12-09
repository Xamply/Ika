//! Async Modrinth + CurseForge project detail fetcher for the Comparador Mod Detail Modal.

use super::scanner::ModInfo;
use image::{RgbaImage, imageops::FilterType};
use std::io::Read;
use std::sync::mpsc;
use winit::event_loop::EventLoopProxy;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DetailMode {
    Mods,
    Textures,
    Shaders,
}

#[derive(Clone)]
pub struct DetailSource {
    pub provider: &'static str,
    pub by_name: bool,
    pub title: String,
    pub summary: String,
    pub body_blocks: Vec<BodyBlock>,
    pub url: Option<String>,
    pub downloads: u64,
    pub links: Vec<(&'static str, String)>,
    pub icon: Option<RgbaImage>,
}

#[derive(Clone)]
pub enum BodyBlock {
    Heading(String),
    Paragraph(String),
    Bullet(String),
}

#[derive(Clone)]
pub struct DetailData {
    pub modrinth: Option<DetailSource>,
    pub curseforge: Option<DetailSource>,
}

pub struct DetailUpdate {
    pub key: String,
    pub data: DetailData,
}

fn norm_name(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect()
}

fn fetch_icon(agent: &ureq::Agent, url: &str) -> Option<RgbaImage> {
    if url.is_empty() {
        return None;
    }
    let resp = agent.get(url).call().ok()?;
    let mut bytes = Vec::new();
    resp.into_reader()
        .take(2 * 1024 * 1024)
        .read_to_end(&mut bytes)
        .ok()?;
    let img = image::load_from_memory(&bytes).ok()?;
    Some(img.resize_to_fill(96, 96, FilterType::Triangle).to_rgba8())
}

fn strip_html_entities(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&nbsp;", " ")
}

fn parse_markdown_or_html(raw: &str) -> Vec<BodyBlock> {
    // Strip HTML tags cleanly while preserving line breaks on block tags
    let with_breaks = raw
        .replace("</p>", "\n\n")
        .replace("<br>", "\n")
        .replace("<br/>", "\n")
        .replace("<br />", "\n")
        .replace("</li>", "\n")
        .replace("<li>", "- ")
        .replace("</h1>", "\n\n")
        .replace("</h2>", "\n\n")
        .replace("</h3>", "\n\n")
        .replace("<h1>", "\n# ")
        .replace("<h2>", "\n## ")
        .replace("<h3>", "\n### ");

    let mut plain = String::with_capacity(with_breaks.len());
    let mut in_tag = false;
    for ch in with_breaks.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => plain.push(ch),
            _ => {}
        }
    }
    let plain = strip_html_entities(&plain);

    let mut blocks = Vec::new();
    let mut para = String::new();
    let flush = |para: &mut String, blocks: &mut Vec<BodyBlock>| {
        let t = para.trim();
        if !t.is_empty() {
            blocks.push(BodyBlock::Paragraph(clean_inline_md(t)));
        }
        para.clear();
    };

    for line in plain.lines() {
        let l = line.trim();
        if l.is_empty() {
            flush(&mut para, &mut blocks);
            continue;
        }
        // Skip pure image lines ![alt](url)
        if l.starts_with("![") && l.ends_with(')') && !l.contains(' ') {
            continue;
        }
        if let Some(h) = l
            .strip_prefix("### ")
            .or_else(|| l.strip_prefix("## "))
            .or_else(|| l.strip_prefix("# "))
        {
            flush(&mut para, &mut blocks);
            let h = clean_inline_md(h.trim_matches('#').trim());
            if !h.is_empty() {
                blocks.push(BodyBlock::Heading(h));
            }
            continue;
        }
        if let Some(b) = l.strip_prefix("- ").or_else(|| l.strip_prefix("* ")) {
            flush(&mut para, &mut blocks);
            let b = clean_inline_md(b.trim());
            if !b.is_empty() {
                blocks.push(BodyBlock::Bullet(b));
            }
            continue;
        }
        if !para.is_empty() {
            para.push(' ');
        }
        para.push_str(l);
        if blocks.len() >= 120 {
            break;
        }
    }
    flush(&mut para, &mut blocks);
    blocks
}

fn clean_inline_md(s: &str) -> String {
    // Strip markdown images ![alt](url), turn [label](url) -> label, remove ** / __ / `
    let mut out = s.to_string();
    while let Some(img_start) = out.find("![") {
        if let Some(mid) = out[img_start..].find("](")
            && let Some(end) = out[img_start + mid + 2..].find(')')
        {
            out.replace_range(img_start..img_start + mid + 2 + end + 1, "");
        } else {
            break;
        }
    }
    while let Some(ls) = out.find('[') {
        if let Some(mid) = out[ls..].find("](")
            && let Some(end) = out[ls + mid + 2..].find(')')
        {
            let label = out[ls + 1..ls + mid].to_string();
            out.replace_range(ls..ls + mid + 2 + end + 1, &label);
        } else {
            break;
        }
    }
    out.replace("**", "")
        .replace("__", "")
        .replace('`', "")
        .trim()
        .to_string()
}

fn fetch_modrinth(agent: &ureq::Agent, m: &ModInfo, mode: DetailMode) -> Option<DetailSource> {
    let ptype = match mode {
        DetailMode::Mods => "mod",
        DetailMode::Textures => "resourcepack",
        DetailMode::Shaders => "shader",
    };
    let mut project_id: Option<String> = None;
    let mut by_name = false;

    if m.sha1.len() == 40
        && let Ok(resp) = agent
            .get(&format!(
                "https://api.modrinth.com/v2/version_file/{}?algorithm=sha1",
                m.sha1
            ))
            .call()
        && let Ok(v) = serde_json::from_reader::<_, serde_json::Value>(resp.into_reader())
    {
        project_id = v.get("project_id").and_then(|x| x.as_str()).map(str::to_string);
    }

    if project_id.is_none() {
        let facets = format!("[[\"project_type:{ptype}\"]]");
        if let Ok(resp) = agent
            .get("https://api.modrinth.com/v2/search")
            .query("query", &m.display_name)
            .query("limit", "5")
            .query("facets", &facets)
            .call()
            && let Ok(v) = serde_json::from_reader::<_, serde_json::Value>(resp.into_reader())
            && let Some(hits) = v.get("hits").and_then(|x| x.as_array())
        {
            let target_name = norm_name(&m.display_name);
            let target_id = norm_name(&m.mod_id);
            if let Some(hit) = hits.iter().find(|h| {
                h.get("title").and_then(|x| x.as_str()).is_some_and(|t| norm_name(t) == target_name)
                    || h.get("slug").and_then(|x| x.as_str()).is_some_and(|s| norm_name(s) == target_id)
            }) {
                project_id = hit.get("project_id").and_then(|x| x.as_str()).map(str::to_string);
                by_name = true;
            }
        }
    }

    let pid = project_id?;
    let p: serde_json::Value = serde_json::from_reader(
        agent
            .get(&format!("https://api.modrinth.com/v2/project/{pid}"))
            .call()
            .ok()?
            .into_reader(),
    )
    .ok()?;
    let title = p.get("title").and_then(|x| x.as_str()).unwrap_or(&m.display_name).to_string();
    let summary = p.get("description").and_then(|x| x.as_str()).unwrap_or("").to_string();
    let body = p.get("body").and_then(|x| x.as_str()).unwrap_or("");
    let slug = p.get("slug").and_then(|x| x.as_str()).unwrap_or("");
    let downloads = p.get("downloads").and_then(|x| x.as_u64()).unwrap_or(0);
    let icon = p
        .get("icon_url")
        .and_then(|x| x.as_str())
        .and_then(|u| fetch_icon(agent, u));

    let mut links = Vec::new();
    for (label, field) in [
        ("Código", "source_url"),
        ("Wiki", "wiki_url"),
        ("Problemas", "issues_url"),
        ("Discord", "discord_url"),
    ] {
        if let Some(u) = p.get(field).and_then(|x| x.as_str())
            && !u.is_empty()
        {
            links.push((label, u.to_string()));
        }
    }

    Some(DetailSource {
        provider: "Modrinth",
        by_name,
        title,
        summary,
        body_blocks: parse_markdown_or_html(body),
        url: (!slug.is_empty()).then(|| format!("https://modrinth.com/{ptype}/{slug}")),
        downloads,
        links,
        icon,
    })
}

fn fetch_curseforge(agent: &ureq::Agent, m: &ModInfo, mode: DetailMode) -> Option<DetailSource> {
    let class_id = match mode {
        DetailMode::Mods => "6",
        DetailMode::Textures => "12",
        DetailMode::Shaders => "6552",
    };
    let key = crate::minecraft::instance_catalog::cf_key().ok()?;
    let base = &*crate::minecraft::instance_catalog::CURSEFORGE;
    let search_url = format!(
        "{base}/mods/search?gameId=432&classId={class_id}&searchFilter={}&pageSize=10",
        url_encode(&m.display_name)
    );
    let resp: serde_json::Value = serde_json::from_reader(agent.get(&search_url).set("x-api-key", &key).call().ok()?.into_reader()).ok()?;
    let hits = resp.get("data").and_then(|x| x.as_array())?;
    let target_name = norm_name(&m.display_name);
    let target_id = norm_name(&m.mod_id);
    let hit = hits.iter().find(|h| {
        h.get("name").and_then(|x| x.as_str()).is_some_and(|t| norm_name(t) == target_name)
            || h.get("slug").and_then(|x| x.as_str()).is_some_and(|s| norm_name(s) == target_id)
    })?;
    let id = hit.get("id").and_then(|x| x.as_u64())?;
    let title = hit.get("name").and_then(|x| x.as_str()).unwrap_or(&m.display_name).to_string();
    let summary = hit.get("summary").and_then(|x| x.as_str()).unwrap_or("").to_string();
    let downloads = hit.get("downloadCount").and_then(|x| x.as_u64()).unwrap_or(0);
    let icon = hit
        .pointer("/logo/thumbnailUrl")
        .or_else(|| hit.pointer("/logo/url"))
        .and_then(|x| x.as_str())
        .and_then(|u| fetch_icon(agent, u));
    let url = hit
        .pointer("/links/websiteUrl")
        .and_then(|x| x.as_str())
        .map(str::to_string);
    let mut links = Vec::new();
    for (label, ptr) in [
        ("Código", "/links/sourceUrl"),
        ("Wiki", "/links/wikiUrl"),
        ("Problemas", "/links/issuesUrl"),
    ] {
        if let Some(u) = hit.pointer(ptr).and_then(|x| x.as_str())
            && !u.is_empty()
        {
            links.push((label, u.to_string()));
        }
    }
    let body_html = agent
        .get(&format!("{base}/mods/{id}/description"))
        .set("x-api-key", &key)
        .call()
        .ok()
        .and_then(|r| serde_json::from_reader::<_, serde_json::Value>(r.into_reader()).ok())
        .and_then(|v| v.get("data").and_then(|x| x.as_str()).map(str::to_string))
        .unwrap_or_default();

    Some(DetailSource {
        provider: "CurseForge",
        by_name: true,
        title,
        summary,
        body_blocks: parse_markdown_or_html(&body_html),
        url,
        downloads,
        links,
        icon,
    })
}

fn url_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            b' ' => out.push_str("%20"),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn detail_agent() -> &'static ureq::Agent {
    static AGENT: std::sync::OnceLock<ureq::Agent> = std::sync::OnceLock::new();
    AGENT.get_or_init(|| {
        ureq::AgentBuilder::new()
            .timeout(std::time::Duration::from_secs(12))
            .user_agent("IkaLauncher/1.6")
            .build()
    })
}

pub fn spawn_fetch(
    key: String,
    m: ModInfo,
    mode: DetailMode,
    tx: mpsc::Sender<DetailUpdate>,
    wake: EventLoopProxy<()>,
) {
    std::thread::spawn(move || {
        let agent = detail_agent();
        let modrinth = fetch_modrinth(agent, &m, mode);
        let curseforge = fetch_curseforge(agent, &m, mode);
        let _ = tx.send(DetailUpdate {
            key,
            data: DetailData { modrinth, curseforge },
        });
        let _ = wake.send_event(());
    });
}
