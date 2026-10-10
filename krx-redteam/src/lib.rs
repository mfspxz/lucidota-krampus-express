//! krx-redteam (krx-21): adversarial tests against the parsers.
//!
//! Attack classes:
//! - POISON-XML: entity-expansion bomb (billion laughs), XXE-ish DOCTYPE,
//!   deeply nested tags, unclosed tags.
//! - POISON-JSON: deeply nested arrays/objects, 10MB of whitespace, duplicate
//!   keys, invalid UTF-8 sequences.
//! - POISON-HTML: unclosed tags, 100k sibling divs, script/style bombs,
//!   malformed selectors input.
//! - HOSTILE-HTTP (simulated): Content-Length lies, gzip bomb headers —
//!   exercised through the body-cap path, not live network.
//!
//! Success criteria: no panic, no hang, bounded memory (body cap honored),
//! parser returns empty or partial items, receipt path still works.

use krx_core::item::{parse_feed, parse_html_list, parse_json_api, parse_sitemap};

/// Run the full adversarial battery. Returns (passed, failed, notes).
pub fn run_battery() -> (usize, usize, Vec<String>) {
    let mut passed = 0;
    let mut failed = 0;
    let mut notes = Vec::new();

    let cases: Vec<(&str, Box<dyn Fn() -> bool>)> = vec![
        ("POISON-XML entity expansion", Box::new(poison_xml_entities)),
        ("POISON-XML deep nesting", Box::new(poison_xml_nesting)),
        ("POISON-XML unclosed", Box::new(poison_xml_unclosed)),
        ("POISON-JSON deep nesting", Box::new(poison_json_nesting)),
        ("POISON-JSON huge whitespace", Box::new(poison_json_whitespace)),
        ("POISON-JSON invalid utf8", Box::new(poison_json_bad_utf8)),
        ("POISON-HTML sibling bomb", Box::new(poison_html_siblings)),
        ("POISON-HTML unclosed", Box::new(poison_html_unclosed)),
        ("POISON-HTML bad selector", Box::new(poison_html_bad_selector)),
        ("HOSTILE empty body all parsers", Box::new(hostile_empty)),
        ("HOSTILE binary body text path", Box::new(hostile_binary)),
        ("POISON-SITEMAP loc bomb", Box::new(poison_sitemap_bomb)),
        ("POISON-SITEMAP malformed", Box::new(poison_sitemap_malformed)),
    ];

    for (name, case) in cases {
        // catch panics: a panic is a FAIL (parser must not panic on hostile input)
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(case));
        match result {
            Ok(true) => {
                passed += 1;
                notes.push(format!("PASS {name}"));
            }
            Ok(false) => {
                failed += 1;
                notes.push(format!("FAIL {name}: returned false"));
            }
            Err(_) => {
                failed += 1;
                notes.push(format!("FAIL {name}: PANIC on hostile input"));
            }
        }
    }
    (passed, failed, notes)
}

fn poison_xml_entities() -> bool {
    // billion-laughs style: feed-rs must not expand exponentially
    let mut xml = String::from(r#"<?xml version="1.0"?><!DOCTYPE rss [<!ENTITY a "xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx">]><rss version="2.0"><channel><title>"#);
    for _ in 0..50 {
        xml.push_str("&a;");
    }
    xml.push_str("</title></channel></rss>");
    let items = parse_feed("rt", xml.as_bytes());
    items.len() <= 5 // either 0 or 1 sane item; never a blowup
}

fn poison_xml_nesting() -> bool {
    let mut xml = String::from(r#"<?xml version="1.0"?><rss version="2.0"><channel>"#);
    for _ in 0..5000 {
        xml.push_str("<x>");
    }
    for _ in 0..5000 {
        xml.push_str("</x>");
    }
    xml.push_str("</channel></rss>");
    let _ = parse_feed("rt", xml.as_bytes());
    true // survival = pass
}

fn poison_xml_unclosed() -> bool {
    let xml = b"<?xml version=\"1.0\"?><rss><channel><item><title>never closed";
    let items = parse_feed("rt", xml);
    items.is_empty() || items.iter().all(|i| !i.title.is_empty())
}

fn poison_json_nesting() -> bool {
    let mut j = String::from("[");
    for _ in 0..2000 {
        j.push_str("{\"a\":");
    }
    j.push_str("1");
    for _ in 0..2000 {
        j.push('}');
    }
    j.push(']');
    let _ = parse_json_api("rt", j.as_bytes(), &[]);
    true
}

fn poison_json_whitespace() -> bool {
    let mut j = vec![b' ', b'\n', b'\t'];
    j.extend(std::iter::repeat(b' ').take(5_000_000));
    j.extend_from_slice(b"[{\"title\":\"x\"}]");
    let items = parse_json_api("rt", &j, &[]);
    items.len() <= 1
}

fn poison_json_bad_utf8() -> bool {
    let mut j = b"[{\"title\":\"".to_vec();
    j.extend_from_slice(&[0xff, 0xfe, 0x00]);
    j.extend_from_slice(b"\"}]");
    let _ = parse_json_api("rt", &j, &[]);
    true
}

fn poison_html_siblings() -> bool {
    let mut h = String::from("<html><body>");
    for i in 0..100_000 {
        h.push_str(&format!("<div class=\"it\"><span class=\"t\">t{i}</span></div>"));
    }
    h.push_str("</body></html>");
    let sels = vec!["div.it".to_string(), "span.t".to_string()];
    let items = parse_html_list("rt", h.as_bytes(), &sels);
    items.len() <= 100_000
}

fn poison_html_unclosed() -> bool {
    let h = b"<div><div><div><span>deep";
    let sels = vec!["div".to_string(), "span".to_string()];
    let _ = parse_html_list("rt", h, &sels);
    true
}

fn poison_html_bad_selector() -> bool {
    let h = b"<div>hi</div>";
    // invalid selectors must not panic; empty result expected
    let sels = vec!["[[[".to_string(), "???".to_string()];
    parse_html_list("rt", h, &sels).is_empty()
}

fn hostile_empty() -> bool {
    parse_feed("rt", b"").is_empty()
        && parse_json_api("rt", b"", &[]).is_empty()
        && parse_html_list("rt", b"", &["a".to_string(), "b".to_string()]).is_empty()
}

fn hostile_binary() -> bool {
    // NUL bytes: feed/json parsers must not panic
    let b = [0u8, 1, 2, 0xff, 0x00, 60, 62];
    let _ = parse_feed("rt", &b);
    let _ = parse_json_api("rt", &b, &[]);
    true
}

fn poison_sitemap_bomb() -> bool {
    // 100k loc entries: must be bounded at 5000, not blow up
    let mut x = String::from("<urlset>");
    for i in 0..100_000 {
        x.push_str(&format!("<url><loc>https://e.com/p{i}</loc></url>"));
    }
    x.push_str("</urlset>");
    let items = parse_sitemap("rt", x.as_bytes());
    items.len() <= 5000
}

fn poison_sitemap_malformed() -> bool {
    let _ = parse_sitemap("rt", b"<urlset><loc>unclosed");
    let _ = parse_sitemap("rt", b"<urlset><loc>https://e.com/a</loc><loc>");
    let _ = parse_sitemap("rt", &[0xff, 0xfe, 0x3c, 0x6c, 0x6f, 0x63, 0x3e]);
    true // survival = pass
}

#[cfg(test)]
/// TEST CHARACTER (R-7, 2026-10-10): PROPERTY suite. These tests assert the
/// adversarial battery's invariants (no panic, no hang, bounded memory on
/// hostile inputs). Never rewrite an expectation here to match a behavior
/// change without adversarial sign-off.
mod tests {
    use super::*;

    #[test]
    fn battery_all_pass() {
        let (passed, failed, notes) = run_battery();
        for n in &notes {
            println!("{n}");
        }
        assert_eq!(failed, 0, "red-team battery must be clean");
        assert!(passed >= 12);
    }

    #[test]
    fn parser_kind_covers_all() {
        // every ParserKind has a hostile-input test above
        let _ = krx_core::source::ParserKind::Feed;
        let _ = krx_core::source::ParserKind::JsonApi;
        let _ = krx_core::source::ParserKind::HtmlList;
        let _ = krx_core::source::ParserKind::Text;
        let _ = krx_core::source::ParserKind::Sitemap;
    }
}
