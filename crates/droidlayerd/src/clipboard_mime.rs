//! MIME negotiation shared by the host clipboard broker and presenter.

/// Choose the canonical host MIME transfers for an offered MIME list.
/// Returns pairs of (wire MIME, canonical MIME) so Android sees stable keys.
pub fn select_host_transfers(offered: &[String]) -> Vec<(String, String)> {
    let mut result: Vec<(String, String)> = Vec::new();
    let find = |pred: &dyn Fn(&str) -> bool| -> Option<String> {
        offered.iter().find(|m| pred(m)).cloned()
    };
    if let Some(mime) = find(&|m| m.eq_ignore_ascii_case("text/plain;charset=utf-8"))
        .or_else(|| find(&|m| m.eq_ignore_ascii_case("UTF8_STRING")))
        .or_else(|| find(&|m| m.eq_ignore_ascii_case("text/plain")))
        .or_else(|| find(&|m| m.eq_ignore_ascii_case("STRING")))
        .or_else(|| find(&|m| m.eq_ignore_ascii_case("TEXT")))
    {
        result.push((mime, "text/plain".into()));
    }
    if let Some(mime) = find(&|m| m.eq_ignore_ascii_case("text/html")) {
        result.push((mime, "text/html".into()));
    }
    let mut image_added = false;
    for candidate in ["image/png", "image/jpeg", "image/webp", "image/gif"] {
        if let Some(mime) = find(&|m| m.eq_ignore_ascii_case(candidate)) {
            result.push((mime.clone(), candidate.into()));
            image_added = true;
            break;
        }
    }
    if !image_added {
        if let Some(mime) = find(&|m| m.to_ascii_lowercase().starts_with("image/")) {
            result.push((mime.clone(), mime.to_ascii_lowercase()));
        }
    }
    if result.is_empty() {
        if let Some(mime) = find(&|m| m.to_ascii_lowercase().starts_with("text/")) {
            result.push((mime, "text/plain".into()));
        }
    }
    result
}

/// MIME aliases offered to host applications for an Android clipboard write.
pub fn mime_aliases(mimes: &[String]) -> Vec<(String, String)> {
    let mut aliases = Vec::new();
    for mime in mimes {
        let key = mime.to_ascii_lowercase();
        if key == "text/plain" || key == "text/plain;charset=utf-8" {
            for alias in [
                "text/plain;charset=utf-8",
                "text/plain;charset=UTF-8",
                "UTF8_STRING",
                "text/plain",
                "STRING",
                "TEXT",
            ] {
                aliases.push((alias.to_string(), mime.clone()));
            }
        } else if key == "text/html" {
            aliases.push(("text/html".into(), mime.clone()));
        } else if key.starts_with("image/") {
            aliases.push((mime.clone(), mime.clone()));
            if key == "image/png" {
                aliases.push(("image/png".into(), mime.clone()));
            }
        } else {
            aliases.push((mime.clone(), mime.clone()));
        }
    }
    aliases
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selects_utf8_text_html_and_image() {
        let offered = vec![
            "text/plain;charset=utf-8".to_string(),
            "text/html".to_string(),
            "image/png".to_string(),
            "image/jpeg".to_string(),
        ];
        let chosen = select_host_transfers(&offered);
        assert_eq!(
            chosen,
            vec![
                ("text/plain;charset=utf-8".into(), "text/plain".into()),
                ("text/html".into(), "text/html".into()),
                ("image/png".into(), "image/png".into()),
            ]
        );
    }

    #[test]
    fn falls_back_to_plain_or_generic_text() {
        assert_eq!(
            select_host_transfers(&["UTF8_STRING".into()]),
            vec![("UTF8_STRING".into(), "text/plain".into())]
        );
        assert_eq!(
            select_host_transfers(&["text/uri-list".into()]),
            vec![("text/uri-list".into(), "text/plain".into())]
        );
        assert!(select_host_transfers(&["application/octet-stream".into()]).is_empty());
    }

    #[test]
    fn android_text_mime_aliases_are_offered() {
        let aliases = mime_aliases(&["text/plain".into(), "image/png".into()]);
        assert!(
            aliases
                .iter()
                .any(|(a, s)| a == "text/plain;charset=utf-8" && s == "text/plain")
        );
        assert!(
            aliases
                .iter()
                .any(|(a, s)| a == "UTF8_STRING" && s == "text/plain")
        );
        assert!(
            aliases
                .iter()
                .any(|(a, s)| a == "image/png" && s == "image/png")
        );
    }
}
