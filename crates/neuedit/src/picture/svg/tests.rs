use std::io::Write as _;

use super::*;

const PNG: &str = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

fn svg(body: &str) -> String {
    format!(
        "<svg xmlns='http://www.w3.org/2000/svg' xmlns:xlink='http://www.w3.org/1999/xlink' \
         width='100' height='100'>{body}</svg>"
    )
}

fn as_url(svg: &str) -> String {
    let escaped: String = svg.bytes().map(|byte| format!("%{byte:02X}")).collect();
    format!("data:image/svg+xml,{escaped}")
}

/// Whether `text` still has the picture it was made with after the check.
fn keeps(text: &str) -> bool {
    check(text.as_bytes()).unwrap().text == text
}

fn error(text: &str) -> String {
    format!("{:#}", check(text.as_bytes()).unwrap_err())
}

/// A real picture in a real file, which usvg's own way would show.
fn other_file() -> (tempfile::TempDir, String) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("other.svg");
    std::fs::write(&path, svg("<rect width='9' height='9'/>")).unwrap();
    let path = path.display().to_string();
    (folder, path)
}

#[test]
fn an_ordinary_svg_is_drawn_as_it_is() {
    let text = svg("<rect width='50' height='50' fill='red'/><text y='20'>字 a</text>");
    let checked = check(text.as_bytes()).unwrap();
    assert!(matches!(checked.text, Cow::Borrowed(kept) if kept == text));
    assert_eq!(checked.scale, 1.0);
    assert!(keeps(&svg(&format!("<image href='{PNG}'/>"))));
}

#[test]
fn other_files_are_left_out_and_the_rest_stays() {
    let (_folder, path) = other_file();
    let rest = "<rect width='50' height='50'/>";
    for picture in [
        format!("<image href='{path}'/>"),
        format!("<image xlink:href='{path}' width='9' height='9'/>"),
        format!("<image href='file://{path}'/>"),
        "<image href='https://example.com/a.png'/>".into(),
        format!("<image href='{PNG}' xlink:href='{path}'/>"),
        format!("<defs><image id='i' href='{path}'/></defs><use href='#i'/>"),
        format!(
            "<filter id='f'><feImage href='{path}'/></filter>\
             <rect width='9' height='9' filter='url(#f)'/>"
        ),
        format!("<pattern id='p' width='9' height='9'><image href='{path}'/></pattern>"),
        "<image href='#other'/>".into(),
    ] {
        let text = svg(&(picture.clone() + rest));
        let checked = check(text.as_bytes()).unwrap();
        assert!(!checked.text.contains(&path), "{picture}");
        assert!(checked.text.contains(rest), "{picture}");
        assert_ne!(checked.text, text, "{picture}");
    }
}

#[test]
fn a_name_hidden_in_an_entity_is_not_read() {
    let (_folder, path) = other_file();
    for (declared, body) in [
        (path.clone(), "<image href='&e;'/>".to_owned()),
        (format!("<image href=\"{path}\"/>"), "&e;&e;".to_owned()),
    ] {
        let text = format!("<!DOCTYPE svg [<!ENTITY e '{declared}'>]>{}", svg(&body));
        // Left out or refused, but never read: the check fails if usvg asks for a file.
        if let Ok(checked) = check(text.as_bytes()) {
            assert!(refused(&checked.text).unwrap().is_empty());
        }
    }
}

#[test]
fn usvg_itself_reads_no_file_even_without_the_first_check() {
    let (_folder, path) = other_file();
    let asks = svg(&format!("<image href='{path}'/>"));
    assert_eq!(
        parse(&asks).unwrap_err().to_string(),
        "it names other files"
    );
}

#[test]
fn an_svg_inside_is_checked_too() {
    let inside = |body: &str| svg(&format!("<image href='{}'/>", as_url(&svg(body))));
    assert!(keeps(&inside("<rect width='9' height='9'/>")));
    // usvg reads no files for one that is inside.
    let (_folder, path) = other_file();
    assert!(keeps(&inside(&format!("<image href='{path}'/>"))));
    let bomb = "<g>".repeat(200) + &"</g>".repeat(200);
    assert!(error(&inside(&bomb)).contains("too deep"));

    let mut deep = svg("<rect width='9' height='9'/>");
    for _ in 0..=MOST_NESTED {
        deep = svg(&format!("<image href='{}'/>", as_url(&deep)));
    }
    assert!(!keeps(&deep));
}

#[test]
fn a_packed_svg_is_unpacked_only_so_far() {
    let pack = |bytes: &[u8]| {
        let mut packer = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        packer.write_all(bytes).unwrap();
        packer.finish().unwrap()
    };
    let text = svg("<rect width='9' height='9'/>");
    assert_eq!(check(&pack(text.as_bytes())).unwrap().text, text);
    assert!(check(&pack(&pack(text.as_bytes()))).is_err());
    let bomb = pack(&vec![b' '; MOST_FILE_BYTES as usize + 1]);
    assert!(bomb.len() < 1_000_000);
    assert!(check(&bomb).unwrap_err().to_string().contains("too large"));
}

#[test]
fn a_large_svg_is_drawn_with_fewer_pixels() {
    let of = |size: &str| {
        let text =
            format!("<svg xmlns='http://www.w3.org/2000/svg' {size}><path d='M0 0H9V9'/></svg>");
        check(text.as_bytes()).unwrap().scale
    };
    assert_eq!(of("width='2000' height='2000'"), 1.0);
    assert_eq!(of("width='4000' height='4000'"), 0.5);
    assert_eq!(of("width='81920' height='10'"), 0.05);
}

#[test]
fn what_takes_too_much_is_refused() {
    let filter = |inside: &str| {
        svg(&format!(
            "<filter id='f' x='0' y='0' width='1' height='1'>{inside}</filter>\
             <rect width='100' height='100' filter='url(#f)'/>"
        ))
    };
    assert!(check(filter("<feGaussianBlur stdDeviation='2'/>").as_bytes()).is_ok());
    assert!(check(filter("<feMorphology radius='2'/>").as_bytes()).is_ok());
    let wide = filter("<feMorphology radius='300'/>").replace("'100'", "'1500'");
    assert!(error(&wide).contains("too long"));

    let layers = "<g opacity='.5'>".repeat(100);
    let body = format!(
        "{layers}<rect width='9000' height='9000'/>{}",
        "</g>".repeat(100)
    );
    let large = svg(&body).replace("'100'", "'9000'");
    assert!(error(&large).contains("too much memory"));

    let pattern = "<pattern id='p' width='1e6' height='1e6' patternUnits='userSpaceOnUse'>\
                   <rect width='9' height='9'/></pattern><rect width='9' height='9' fill='url(#p)'/>";
    assert!(error(&svg(pattern)).contains("too much memory"));
}

/// The checks hold for what GPUI draws with only if it is the same code, and the costs were
/// measured with it. After an update of GPUI: use its versions here, measure `cost` again.
#[test]
fn gpui_draws_with_the_versions_that_were_checked() {
    let lock = include_str!("../../../../../Cargo.lock");
    for (name, version) in [
        ("usvg", "0.49."),
        ("resvg", "0.49."),
        ("roxmltree", "0.21."),
    ] {
        let versions: Vec<_> = lock
            .split(&format!("name = \"{name}\"\nversion = \""))
            .skip(1)
            .collect();
        assert_eq!(versions.len(), 1, "{name}: one version for both");
        assert!(versions[0].starts_with(version), "{name}: measure again");
    }
}
