// Details from a model's source page (docs/spec.md, "Details from the source URL"): the title, the
// designer, tags and a description, read when the person asks, and shown for review before anything
// is saved. Nothing here writes to the catalog or the store.
//
// - Printables and MakerWorld have public JSON APIs that give all four; their pages are rendered in
//   the browser (or refused to non-browsers), so the page itself has little to read.
// - Any other page, Thingiverse included, is read for schema.org JSON-LD and the usual meta tags
//   (og:title, og:description, author, keywords). Thingiverse puts the designer in the JSON-LD
//   "brand", and no tags.
//
// Only the URL the person typed is fetched (plus the site's own API for it), over HTTPS or HTTP,
// with nothing about the person or their files sent along. The app names itself in the user agent;
// a site that refuses apps (Thingiverse often does) gets a message saying so, and the person fills
// the fields in by hand.

use crate::catalog::normalize_tag;
use crate::error::{msg, AppResult};
use regex::Regex;
use serde::Serialize;
use serde_json::{json, Value};
use std::sync::LazyLock;
use std::time::Duration;

#[derive(Debug, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SourceDetails {
    /// "Printables", "MakerWorld", "Thingiverse" or the page's host.
    pub site: String,
    pub title: Option<String>,
    pub designer: Option<String>,
    /// Normalised as the catalog stores them, without duplicates.
    pub tags: Vec<String>,
    /// Plain text.
    pub description: Option<String>,
}

/// A description longer than this is cut, at a line break where there is one.
const MAX_DESCRIPTION: usize = 2000;
const MAX_TAGS: usize = 25;

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(20)))
        // The app says what it is. A site that refuses apps is reported as such, never worked around.
        .user_agent(concat!("3D-Model-Manager/", env!("CARGO_PKG_VERSION"), " (+https://github.com/pluptak/3d-model-manager)"))
        .build()
        .into()
}

fn net_error(site: &str, e: ureq::Error) -> crate::error::AppError {
    match e {
        ureq::Error::StatusCode(403) | ureq::Error::StatusCode(429) => {
            msg(format!("{site} refused the request (it may be blocking apps). Fill the details in by hand."))
        }
        ureq::Error::StatusCode(404) => msg(format!("{site} has no page there. Check the URL.")),
        ureq::Error::StatusCode(code) => msg(format!("{site} answered with error {code}")),
        e => msg(format!("Couldn't reach {site}: {e}")),
    }
}

/// The host of an http(s) URL, lowercase and without "www.".
fn host_of(url: &str) -> Option<String> {
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"))?;
    let host = rest.split(['/', '?', '#']).next()?.split('@').last()?.split(':').next()?.to_ascii_lowercase();
    (!host.is_empty()).then(|| host.trim_start_matches("www.").to_string())
}

fn capture(re: &Regex, text: &str) -> Option<String> {
    re.captures(text).and_then(|c| c.get(1)).map(|m| m.as_str().to_string())
}

pub fn fetch(raw_url: &str) -> AppResult<SourceDetails> {
    let url = raw_url.trim();
    let host = host_of(url).ok_or_else(|| msg("That isn't a web address (it should start with https://)"))?;
    static PRINTABLES: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"/model/(\d+)").unwrap());
    static MAKERWORLD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"/models/(\d+)").unwrap());

    let mut details = if host == "printables.com" || host.ends_with(".printables.com") {
        let id = capture(&PRINTABLES, url).ok_or_else(|| msg("That Printables address has no model number in it"))?;
        printables(&id)?
    } else if host == "makerworld.com" || host.ends_with(".makerworld.com") {
        let id = capture(&MAKERWORLD, url).ok_or_else(|| msg("That MakerWorld address has no model number in it"))?;
        makerworld(&id)?
    } else {
        let site = if host.ends_with("thingiverse.com") { "Thingiverse".to_string() } else { host.clone() };
        let html = agent()
            .get(url)
            .header("accept", "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8")
            .call().map_err(|e| net_error(&site, e))?.body_mut().read_to_string().map_err(|e| msg(format!("{site}: {e}")))?;
        from_html(&site, &html)
    };
    tidy(&mut details);
    if details.title.is_none() && details.designer.is_none() && details.tags.is_empty() && details.description.is_none() {
        return Err(msg(format!("Found nothing to use on {}", details.site)));
    }
    Ok(details)
}

fn printables(id: &str) -> AppResult<SourceDetails> {
    let query = json!({
        "query": "query Print($id: ID!) { print(id: $id) { name summary description user { publicUsername } tags { name } } }",
        "variables": { "id": id },
    });
    let v: Value = agent()
        .post("https://api.printables.com/graphql/")
        .header("content-type", "application/json")
        .send_json(&query)
        .map_err(|e| net_error("Printables", e))?
        .body_mut()
        .read_json()
        .map_err(|e| msg(format!("Printables: {e}")))?;
    let print = &v["data"]["print"];
    if print.is_null() {
        return Err(msg("Printables has no model with that number"));
    }
    Ok(from_printables(print))
}

fn from_printables(print: &Value) -> SourceDetails {
    let summary = text(print["summary"].as_str());
    let description = text(print["description"].as_str());
    SourceDetails {
        site: "Printables".into(),
        title: text(print["name"].as_str()),
        designer: text(print["user"]["publicUsername"].as_str()),
        tags: strings(&print["tags"], "name"),
        description: match (summary, description) {
            (Some(s), Some(d)) if !d.starts_with(&s) => Some(format!("{s}\n\n{d}")),
            (s, d) => d.or(s),
        },
    }
}

fn makerworld(id: &str) -> AppResult<SourceDetails> {
    let v: Value = agent()
        .get(&format!("https://makerworld.com/api/v1/design-service/design/{id}"))
        .call()
        .map_err(|e| net_error("MakerWorld", e))?
        .body_mut()
        .read_json()
        .map_err(|e| msg(format!("MakerWorld: {e}")))?;
    if v["id"].as_i64().unwrap_or(0) == 0 {
        return Err(msg("MakerWorld has no model with that number"));
    }
    Ok(from_makerworld(&v))
}

fn from_makerworld(v: &Value) -> SourceDetails {
    let tags = v["tags"].as_array().map(|a| a.iter().filter_map(|t| t.as_str().map(String::from)).collect()).unwrap_or_default();
    SourceDetails {
        site: "MakerWorld".into(),
        title: text(v["title"].as_str()),
        designer: text(v["designCreator"]["name"].as_str()),
        tags,
        description: text(v["summary"].as_str()),
    }
}

/// An array of objects → each one's `key` as a string.
fn strings(v: &Value, key: &str) -> Vec<String> {
    v.as_array().map(|a| a.iter().filter_map(|t| t[key].as_str().map(String::from)).collect()).unwrap_or_default()
}

/// A page's own description of itself: JSON-LD first, then the meta tags.
fn from_html(site: &str, html: &str) -> SourceDetails {
    static LD: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"(?is)<script[^>]*type\s*=\s*["']application/ld\+json["'][^>]*>(.*?)</script>"#).unwrap());
    static TITLE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?is)<title[^>]*>(.*?)</title>").unwrap());

    let mut d = SourceDetails { site: site.to_string(), ..Default::default() };
    for block in LD.captures_iter(html).filter_map(|c| serde_json::from_str::<Value>(c[1].trim()).ok()) {
        // A block is an object, a list of them, or an object with an @graph list.
        let items: Vec<&Value> = match &block {
            Value::Array(a) => a.iter().collect(),
            Value::Object(o) if o.contains_key("@graph") => block["@graph"].as_array().map(|a| a.iter().collect()).unwrap_or_default(),
            other => vec![other],
        };
        for item in items {
            let kind = item["@type"].as_str().unwrap_or("");
            if !matches!(kind, "Product" | "CreativeWork" | "3DModel" | "Thing" | "Article" | "WebPage" | "ItemPage") {
                continue;
            }
            d.title = d.title.or_else(|| text(item["name"].as_str()));
            d.description = d.description.or_else(|| text(item["description"].as_str()));
            let person = |v: &Value| v["name"].as_str().map(String::from).or_else(|| v.as_str().map(String::from));
            d.designer = d.designer.or_else(|| {
                let a = &item["author"];
                let a = if let Value::Array(list) = a { list.first().unwrap_or(&Value::Null) } else { a };
                person(a).or_else(|| person(&item["creator"])).or_else(|| person(&item["brand"])).and_then(|s| text(Some(&s)))
            });
            if d.tags.is_empty() {
                d.tags = match &item["keywords"] {
                    Value::String(s) => s.split(',').map(String::from).collect(),
                    Value::Array(a) => a.iter().filter_map(|k| k.as_str().map(String::from)).collect(),
                    _ => Vec::new(),
                };
            }
        }
    }

    let og_title = meta(html, "og:title");
    // Thingiverse and others: "Model name by Designer".
    if let (Some(t), Some(designer)) = (&og_title, &d.designer) {
        if d.title.is_none() {
            d.title = t.strip_suffix(&format!(" by {designer}")).map(String::from).or(Some(t.clone()));
        }
    }
    d.title = d.title.or(og_title).or_else(|| capture(&TITLE, html).and_then(|t| text(Some(&t))));
    d.description = d.description.or_else(|| meta(html, "og:description")).or_else(|| meta(html, "description"));
    d.designer = d.designer.or_else(|| meta(html, "author").filter(|a| !a.to_ascii_lowercase().ends_with(".com")));
    d
}

/// The content of `<meta name|property="key" content="…">`, attributes in either order.
fn meta(html: &str, key: &str) -> Option<String> {
    static TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?is)<meta\s[^>]*>").unwrap());
    static ATTR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?is)([a-z:-]+)\s*=\s*(?:"([^"]*)"|'([^']*)')"#).unwrap());
    for tag in TAG.find_iter(html) {
        let mut name = None;
        let mut content = None;
        for a in ATTR.captures_iter(tag.as_str()) {
            let value = a.get(2).or(a.get(3)).map(|m| m.as_str()).unwrap_or("");
            match a[1].to_ascii_lowercase().as_str() {
                "name" | "property" => name = Some(value.to_ascii_lowercase()),
                "content" => content = Some(value.to_string()),
                _ => {}
            }
        }
        if name.as_deref() == Some(key) {
            return text(content.as_deref());
        }
    }
    None
}

/// HTML or plain text → trimmed plain text with paragraphs kept, or None when nothing is left.
fn text(s: Option<&str>) -> Option<String> {
    static BREAK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)<br\s*/?>|</(p|div|li|h[1-6]|tr)>").unwrap());
    static TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<[^>]*>").unwrap());
    static SPACES: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[ \t\u{a0}]+").unwrap());
    static BLANKS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\n\s*\n\s*(\n\s*)*").unwrap());
    let s = s?.replace("\r\n", "\n");
    let s = BREAK.replace_all(&s, "\n");
    let s = TAG.replace_all(&s, "");
    let s = decode_entities(&s);
    let s = SPACES.replace_all(&s, " ");
    let lines: Vec<&str> = s.lines().map(str::trim).collect();
    let s = BLANKS.replace_all(lines.join("\n").trim(), "\n\n").into_owned();
    (!s.is_empty()).then_some(s)
}

fn decode_entities(s: &str) -> String {
    static ENTITY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"&(#[0-9]+|#[xX][0-9a-fA-F]+|[a-zA-Z]+);").unwrap());
    ENTITY
        .replace_all(s, |c: &regex::Captures| {
            let e = &c[1];
            let ch = if let Some(hex) = e.strip_prefix("#x").or_else(|| e.strip_prefix("#X")) {
                u32::from_str_radix(hex, 16).ok().and_then(char::from_u32)
            } else if let Some(dec) = e.strip_prefix('#') {
                dec.parse().ok().and_then(char::from_u32)
            } else {
                match e {
                    "amp" => Some('&'),
                    "lt" => Some('<'),
                    "gt" => Some('>'),
                    "quot" => Some('"'),
                    "apos" => Some('\''),
                    "nbsp" => Some(' '),
                    _ => None,
                }
            };
            ch.map(String::from).unwrap_or_else(|| c[0].to_string())
        })
        .into_owned()
}

/// Tags as the catalog stores them, the description cut to a sensible length.
fn tidy(d: &mut SourceDetails) {
    let mut tags: Vec<String> = Vec::new();
    for t in d.tags.iter().filter_map(|t| normalize_tag(t)) {
        if !tags.contains(&t) && tags.len() < MAX_TAGS {
            tags.push(t);
        }
    }
    d.tags = tags;
    if let Some(desc) = &d.description {
        if desc.chars().count() > MAX_DESCRIPTION {
            let cut: String = desc.chars().take(MAX_DESCRIPTION).collect();
            let cut = match cut.rfind('\n') {
                Some(i) if i > MAX_DESCRIPTION / 2 => cut[..i].to_string(),
                _ => cut,
            };
            d.description = Some(format!("{}…", cut.trim_end()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosts_are_read_from_web_addresses_only() {
        assert_eq!(host_of("https://www.printables.com/model/3161-3d-benchy").as_deref(), Some("printables.com"));
        assert_eq!(host_of("http://MakerWorld.com:443/en/models/1?x").as_deref(), Some("makerworld.com"));
        assert_eq!(host_of("file:///C:/x"), None);
        assert_eq!(host_of("printables.com/model/1"), None);
    }

    #[test]
    fn printables_and_makerworld_answers_become_details() {
        let p = from_printables(&json!({
            "name": "3D BENCHY", "summary": "A test boat.", "description": "<p>Print it at 0.2&nbsp;mm.</p><p>Have fun &amp; enjoy</p>",
            "user": { "publicUsername": "Prusa Research" }, "tags": [{ "name": "boat" }, { "name": "Test Model" }]
        }));
        assert_eq!(p.title.as_deref(), Some("3D BENCHY"));
        assert_eq!(p.designer.as_deref(), Some("Prusa Research"));
        assert_eq!(p.tags, vec!["boat", "Test Model"]);
        assert_eq!(p.description.as_deref(), Some("A test boat.\n\nPrint it at 0.2 mm.\nHave fun & enjoy"));

        let mut m = from_makerworld(&json!({
            "id": 3005631, "title": "Art Face Glasses Stand", "designCreator": { "name": "Mohammed" },
            "tags": ["glasses stand", "Home Decor", "home decor"], "summary": "<p>A stylish stand.</p>"
        }));
        tidy(&mut m);
        assert_eq!(m.tags, vec!["glasses-stand", "home-decor"]);
        assert_eq!(m.description.as_deref(), Some("A stylish stand."));
    }

    #[test]
    fn a_page_is_read_for_json_ld_then_meta_tags() {
        let thingiverse = r##"<html><head>
            <meta property="og:title" content="#3DBenchy - The jolly torture-test by CreativeTools"/>
            <meta name="author" content="Thingiverse.com"/>
            <script type="application/ld+json">{"@context":"https://schema.org/","@type":"Product",
              "name":"#3DBenchy - The jolly torture-test","description":"A boat &amp; a test.","brand":{"@type":"Brand","name":"CreativeTools"}}</script>
            </head></html>"##;
        let d = from_html("Thingiverse", thingiverse);
        assert_eq!(d.title.as_deref(), Some("#3DBenchy - The jolly torture-test"));
        assert_eq!(d.designer.as_deref(), Some("CreativeTools"));
        assert_eq!(d.description.as_deref(), Some("A boat & a test."));

        let plain = r#"<meta content='Gear set' property='og:title'><meta name="description" content="Two gears"><meta name="author" content="Ann">"#;
        let d = from_html("example.com", plain);
        assert_eq!((d.title.as_deref(), d.designer.as_deref(), d.description.as_deref()), (Some("Gear set"), Some("Ann"), Some("Two gears")));

        let by = r#"<meta property="og:title" content="Hook by Bob"><script type="application/ld+json">{"@type":"Thing","author":[{"name":"Bob"}]}</script>"#;
        assert_eq!(from_html("x", by).title.as_deref(), Some("Hook"));
    }

    #[test]
    fn long_descriptions_are_cut_at_a_line() {
        let mut d = SourceDetails { description: Some(format!("{}\n{}", "a".repeat(1500), "b".repeat(1000))), ..Default::default() };
        tidy(&mut d);
        assert_eq!(d.description.unwrap(), format!("{}…", "a".repeat(1500)));
    }

    /// Fetches the real sites: `cargo test live_sites -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn live_sites() {
        for url in [
            "https://www.printables.com/model/3161-3d-benchy",
            "https://makerworld.com/en/models/3005631",
        ] {
            let d = fetch(url).unwrap_or_else(|e| panic!("{url}: {e}"));
            println!("{url}
  {:?} by {:?}
  tags {:?}
  {:?}
", d.title, d.designer, d.tags, d.description.map(|s| s.chars().take(80).collect::<String>()));
            assert!(d.title.is_some() && d.designer.is_some(), "{url}");
        }
    }
}
