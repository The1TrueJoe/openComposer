//! A driver's own documentation, read out of its file: the page a dealer reads before setting
//! the driver up. A `.c4z` names it in driver.xml (`<documentation file="…"/>`) or just ships a
//! `documentation.*` file; an older `.c4i` carries the text inline in `<documentation>`.
//!
//! Bytes in, documentation out: where the file comes from is the caller's business, and this
//! neither renders nor sanitises. HTML and Markdown are returned as the driver wrote them (the
//! caller must sanitise before showing them); RTF is turned into plain HTML by `rtf-parser`.

use std::io::Read;

use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DocFormat {
    Html,
    Markdown,
    Text,
    /// A PDF: `content` is empty (it isn't shown in the app).
    Pdf,
}

#[derive(Clone, Debug, Serialize)]
pub struct DriverDocs {
    /// The file inside the package, or `driver.xml` for inline text.
    pub path: String,
    pub format: DocFormat,
    /// The driver shipped RTF; `content` is the HTML made from it (its pictures are dropped).
    pub from_rtf: bool,
    pub content: String,
    /// Pictures the page names (under `www/`, `doc/`, `docs/` or beside the page), by their path
    /// in the package. Empty unless asked for.
    #[serde(skip)]
    pub images: Vec<DocImage>,
    /// The PDF itself when the page is one (`content` is then empty). None unless asked for.
    #[serde(skip)]
    pub pdf: Option<Vec<u8>>,
}

#[derive(Clone, Debug)]
pub struct DocImage {
    pub path: String,
    pub mime: &'static str,
    pub bytes: Vec<u8>,
}

// RTF pages carry their pictures inline: a real driver's runs to 7 MB.
const MAX_DOC: u64 = 16 << 20;
const MAX_IMAGE: u64 = 2 << 20;
const MAX_IMAGES: u64 = 8 << 20;

/// The documentation in a driver file, if it has any. `with_files` also reads the page's
/// pictures, or the PDF when the page is one.
pub fn read(filename: &str, bytes: &[u8], with_files: bool) -> Option<DriverDocs> {
    let xml = crate::drivers::driver_xml(filename, bytes);
    let declared = xml.as_deref().and_then(declared);
    let mut zip = bytes.starts_with(b"PK\x03\x04").then(|| zip::ZipArchive::new(std::io::Cursor::new(bytes)).ok()).flatten();

    let (path, raw) = match (declared, zip.as_mut()) {
        (Some(Declared::Inline(text)), _) => ("driver.xml".to_string(), text),
        (declared, Some(z)) => {
            let names = entry_names(z);
            let mut path = match declared {
                Some(Declared::File(file)) => find_entry(&names, &file).or_else(|| find_entry(&names, &format!("www/{file}"))).or_else(|| guess(&names)),
                _ => guess(&names),
            }?;
            if ext_of(&path) == "pdf" {
                let pdf = if with_files { Some(entry_bytes(z, &path)?) } else { None };
                return Some(DriverDocs { path, format: DocFormat::Pdf, from_rtf: false, content: String::new(), images: vec![], pdf });
            }
            let mut text = entry_text(z, &path)?;
            // Some drivers' page is a script app (a React build in www/documentation/), which shows
            // nothing once sanitised; they ship the same text as Markdown beside it.
            if matches!(ext_of(&path).as_str(), "html" | "htm") && text.to_ascii_lowercase().contains("<script") {
                if let Some((md, t)) = markdown_in(&names).and_then(|md| entry_text(z, &md).map(|t| (md, t))) {
                    (path, text) = (md, t);
                }
            }
            (path, text)
        }
        _ => return None,
    };
    if raw.trim().is_empty() {
        return None;
    }
    let ext = ext_of(&path);
    let looks_rtf = raw.trim_start().starts_with("{\\rtf");
    let (format, from_rtf, content) = if looks_rtf || ext == "rtf" {
        (DocFormat::Html, true, rtf_to_html(&raw)?)
    } else {
        let format = match ext.as_str() {
            "html" | "htm" => DocFormat::Html,
            "md" | "markdown" => DocFormat::Markdown,
            _ if raw.trim_start().starts_with('<') => DocFormat::Html,
            _ => DocFormat::Text,
        };
        (format, false, raw)
    };
    let images = match (with_files && !from_rtf, zip.as_mut()) {
        (true, Some(z)) => images(z, &path, &content),
        _ => vec![],
    };
    Some(DriverDocs { path, format, from_rtf, content, images, pdf: None })
}

fn entry_names<R: Read + std::io::Seek>(z: &zip::ZipArchive<R>) -> Vec<String> {
    z.file_names().filter_map(Result::ok).map(|n| n.into_owned()).collect()
}

fn ext_of(path: &str) -> String {
    path.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default()
}

/// A Markdown documentation file in the package, the shallowest first.
fn markdown_in(names: &[String]) -> Option<String> {
    names
        .iter()
        .filter(|n| {
            let l = n.to_ascii_lowercase();
            let base = l.rsplit('/').next().unwrap_or(&l);
            base == "documentation.md" || base == "readme.md"
        })
        .min_by_key(|n| (!n.to_ascii_lowercase().ends_with("documentation.md"), n.matches('/').count()))
        .cloned()
}

enum Declared {
    File(String),
    Inline(String),
}

/// What driver.xml's `<documentation>` says: a file to read, or the text itself.
fn declared(xml: &str) -> Option<Declared> {
    let doc = roxmltree::Document::parse_with_options(xml, roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() }).ok()?;
    let node = doc.descendants().find(|n| n.has_tag_name("documentation"))?;
    if let Some(file) = node.attribute("file").map(str::trim).filter(|f| !f.is_empty()) {
        return Some(Declared::File(file.trim_start_matches('/').to_string()));
    }
    let text: String = node.descendants().filter(|n| n.is_text()).filter_map(|n| n.text()).collect();
    (!text.trim().is_empty()).then_some(Declared::Inline(text))
}

/// The entry with this path, any case.
fn find_entry(names: &[String], path: &str) -> Option<String> {
    let want = path.trim_start_matches("./").to_ascii_lowercase();
    names.iter().find(|n| n.to_ascii_lowercase() == want).cloned()
}

/// A documentation file the driver didn't declare: `documentation.*` (or a README), HTML before
/// Markdown before RTF before text, the shallowest first.
fn guess(names: &[String]) -> Option<String> {
    names
        .iter()
        .filter_map(|n| {
            let lower = n.to_ascii_lowercase();
            let base = lower.rsplit('/').next().unwrap_or(&lower);
            let (stem, ext) = base.rsplit_once('.')?;
            if stem != "documentation" && stem != "readme" {
                return None;
            }
            let rank = match ext {
                "html" | "htm" => 0,
                "md" | "markdown" => 1,
                "rtf" => 2,
                "txt" => 3,
                "pdf" => 4,
                _ => return None,
            };
            Some(((stem != "documentation") as u8, rank, lower.matches('/').count(), n.clone()))
        })
        .min()
        .map(|(_, _, _, n)| n)
}

fn entry_bytes<R: Read + std::io::Seek>(z: &mut zip::ZipArchive<R>, path: &str) -> Option<Vec<u8>> {
    let f = z.by_name(path).ok()?;
    if f.size() > MAX_DOC {
        return None;
    }
    let mut buf = Vec::new();
    f.take(MAX_DOC).read_to_end(&mut buf).ok()?;
    Some(buf)
}

fn entry_text<R: Read + std::io::Seek>(z: &mut zip::ZipArchive<R>, path: &str) -> Option<String> {
    entry_bytes(z, path).map(|b| String::from_utf8_lossy(&b).into_owned())
}

fn image_mime(path: &str) -> Option<&'static str> {
    Some(match path.rsplit_once('.')?.1.to_ascii_lowercase().as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "svg" => "image/svg+xml",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        _ => return None,
    })
}

/// Pictures near the documentation whose file name it mentions (a www folder also holds the
/// driver's icons and web pages), within size limits.
fn images<R: Read + std::io::Seek>(z: &mut zip::ZipArchive<R>, doc_path: &str, content: &str) -> Vec<DocImage> {
    let dir = doc_path.rsplit_once('/').map(|(d, _)| format!("{}/", d.to_ascii_lowercase())).unwrap_or_default();
    let text = content.to_ascii_lowercase();
    let names: Vec<String> = entry_names(z)
        .into_iter()
        .filter(|n| {
            let l = n.to_ascii_lowercase();
            let base = l.rsplit('/').next().unwrap_or(&l);
            image_mime(&l).is_some()
                && !base.is_empty()
                && text.contains(base)
                && (l.starts_with("www/") || l.starts_with("doc/") || l.starts_with("docs/") || (!dir.is_empty() && l.starts_with(&dir)))
        })
        .collect();
    let mut total = 0;
    let mut out = Vec::new();
    for name in names {
        let Ok(f) = z.by_name(&name) else { continue };
        if f.size() > MAX_IMAGE || total + f.size() > MAX_IMAGES {
            continue;
        }
        total += f.size();
        let mut bytes = Vec::new();
        if f.take(MAX_IMAGE).read_to_end(&mut bytes).is_ok() {
            out.push(DocImage { mime: image_mime(&name).unwrap_or("application/octet-stream"), path: name, bytes });
        }
    }
    out
}

/// RTF as simple HTML: paragraphs, bold, italic, underline, strike, super/subscript.
pub fn rtf_to_html(rtf: &str) -> Option<String> {
    let doc = rtf_parser::RtfDocument::try_from(prepare_rtf(rtf).as_str()).ok()?;
    let esc = crate::xml::escape;
    let mut html = String::from("<p>");
    for block in &doc.body {
        let p = &block.painter;
        let tags: Vec<&str> = [(p.bold, "b"), (p.italic, "i"), (p.underline, "u"), (p.strike, "s"), (p.superscript, "sup"), (p.subscript, "sub")]
            .into_iter()
            .filter_map(|(on, t)| on.then_some(t))
            .collect();
        let open: String = tags.iter().map(|t| format!("<{t}>")).collect();
        let close: String = tags.iter().rev().map(|t| format!("</{t}>")).collect();
        let segments: Vec<String> = block.text.split('\n').map(|s| esc(&s.replace('\r', "").replace('\t', "    "))).collect();
        let parts: Vec<String> = segments.iter().map(|s| if s.is_empty() { String::new() } else { format!("{open}{s}{close}") }).collect();
        html.push_str(&parts.join("</p><p>"));
    }
    html.push_str("</p>");
    Some(html.replace("<p></p>", ""))
}

/// Two things `rtf-parser` doesn't do for us: `\par` ends a paragraph (it drops it, so we turn it
/// into `\line`, which it keeps), and picture, object and info groups are not text (it would
/// print a picture's hex). Escaped `\\`, `\{` and `\}` are left alone.
fn prepare_rtf(rtf: &str) -> String {
    const SKIP: [&str; 6] = ["pict", "object", "info", "header", "footer", "nonshppict"];
    let b = rtf.as_bytes();
    let mut out = String::with_capacity(rtf.len());
    let mut i = 0;
    let word_at = |at: usize, w: &str| b[at..].starts_with(w.as_bytes()) && !b.get(at + w.len()).is_some_and(u8::is_ascii_alphabetic);
    while i < b.len() {
        match b[i] {
            b'\\' if matches!(b.get(i + 1), Some(b'\\' | b'{' | b'}')) => {
                out.push_str(&rtf[i..i + 2]);
                i += 2;
                continue;
            }
            b'\\' if word_at(i + 1, "par") => {
                out.push_str("\\line");
                i += 4;
                continue;
            }
            b'{' => {
                let mut j = i + 1;
                while j < b.len() && b[j].is_ascii_whitespace() {
                    j += 1;
                }
                if b.get(j) == Some(&b'\\') && SKIP.iter().any(|w| word_at(j + 1, w)) {
                    i = group_end(b, i);
                    continue;
                }
            }
            _ => {}
        }
        let ch = rtf[i..].chars().next().unwrap_or(' ');
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// The index just past the `}` that closes the group opening at `start`.
fn group_end(b: &[u8], start: usize) -> usize {
    let mut depth = 0usize;
    let mut i = start;
    while i < b.len() {
        match b[i] {
            b'\\' => i += 1,
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return i + 1;
                }
            }
            _ => {}
        }
        i += 1;
    }
    b.len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn c4z(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for (name, body) in files {
            w.start_file(*name, zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored)).unwrap();
            w.write_all(body).unwrap();
        }
        w.finish().unwrap().into_inner()
    }

    #[test]
    fn reads_the_declared_page_and_its_pictures() {
        let xml = br#"<devicedata><name>X</name><config><documentation file="www/documentation.html"/></config></devicedata>"#;
        let z = c4z(&[
            ("driver.xml", xml),
            ("www/documentation.html", b"<h1>Setup</h1><img src=\"images/a.png\">"),
            ("www/images/a.png", b"\x89PNG"),
            ("www/icons/device.png", b"\x89PNG"),
            ("driver.lua", b"print(1)"),
        ]);
        let d = read("x.c4z", &z, true).unwrap();
        assert_eq!(d.path, "www/documentation.html");
        assert_eq!(d.format, DocFormat::Html);
        assert!(d.content.contains("Setup"));
        assert_eq!(d.images.len(), 1);
        assert_eq!(d.images[0].path, "www/images/a.png");
        assert!(read("x.c4z", &z, false).unwrap().images.is_empty());
    }

    #[test]
    fn guesses_an_undeclared_file_preferring_html() {
        let z = c4z(&[
            ("driver.xml", b"<devicedata><name>X</name></devicedata>"),
            ("documentation.rtf", b"{\\rtf1 hi\\par}"),
            ("www/documentation.html", b"<p>html</p>"),
        ]);
        assert_eq!(read("x.c4z", &z, false).unwrap().path, "www/documentation.html");
        let md = c4z(&[("driver.xml", b"<devicedata/>"), ("README.md", b"# Hello")]);
        let d = read("x.c4z", &md, false).unwrap();
        assert_eq!(d.format, DocFormat::Markdown);
        assert!(read("x.c4z", &c4z(&[("driver.xml", b"<devicedata/>")]), false).is_none());
    }

    #[test]
    fn a_script_app_page_gives_way_to_its_markdown() {
        let xml = br#"<devicedata><documentation file = 'www/documentation/index.html'/></devicedata>"#;
        let z = c4z(&[
            ("driver.xml", xml),
            ("www/documentation/index.html", b"<div id=\"root\"></div><script src=\"static/js/main.js\"></script>"),
            ("www/documentation.md", b"# Real docs"),
        ]);
        let d = read("x.c4z", &z, false).unwrap();
        assert_eq!((d.path.as_str(), d.format), ("www/documentation.md", DocFormat::Markdown));
        let pdf = c4z(&[("driver.xml", br#"<devicedata><documentation file="www/documentation.pdf" /></devicedata>"#), ("www/documentation.pdf", b"%PDF-1.4")]);
        let d = read("x.c4z", &pdf, false).unwrap();
        assert_eq!((d.format, d.content.as_str(), d.pdf), (DocFormat::Pdf, "", None));
        assert_eq!(read("x.c4z", &pdf, true).unwrap().pdf.as_deref(), Some(&b"%PDF-1.4"[..]));
    }

    #[test]
    fn inline_c4i_text() {
        let xml = b"<devicedata><name>X</name><documentation>Wire it to HDMI 1.</documentation></devicedata>";
        let d = read("x.c4i", xml, false).unwrap();
        assert_eq!((d.path.as_str(), d.format, d.content.as_str()), ("driver.xml", DocFormat::Text, "Wire it to HDMI 1."));
    }

    #[test]
    fn rtf_keeps_paragraphs_and_styles_and_drops_pictures() {
        let rtf = r"{\rtf1\ansi{\fonttbl\f0\fswiss Helvetica;}\f0\pard First {\b bold} line.\par
{\pict\wmetafile8 0102abcdef}Second \{x\}.\par}";
        let html = rtf_to_html(rtf).unwrap();
        assert!(html.contains("<b>bold</b>"), "{html}");
        assert!(html.contains("</p><p>"), "{html}");
        assert!(!html.contains("abcdef"), "{html}");
        assert!(html.contains("Second {x}."), "{html}");
    }
}
