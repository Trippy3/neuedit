//! Make WebKitGTK accept `system-ui` and its relatives as the desktop's Japanese font.
//!
//! Agent-written CSS often starts with `system-ui, -apple-system, "Segoe UI", ...`. WebKit
//! asks fontconfig for each family of that list, for every font size and weight, and keeps a
//! result only if fontconfig returns the family it asked for or one strongly aliased to it.
//! `system-ui` has no such alias on Linux, so WebKit went on through every missing macOS and
//! Windows family: a real 5,000-character report made some 680 full fontconfig matches, and
//! took 1.34 s to load instead of 0.63 s.
//!
//! This writes a fontconfig file that includes the system's configuration and adds strong
//! aliases for the families that mean "the system UI font", and points `FONTCONFIG_FILE` at it.
//! It changes nothing outside this process and its children (WebKit's web processes). Specific
//! families such as "Segoe UI" are left alone: they say what the page's author asked for.

#[cfg(target_os = "linux")]
pub fn init() {
    if std::env::var_os("NE_NO_FC_ALIAS").is_some() {
        return;
    }
    match write_config() {
        // SAFETY: called first thing in `main`, before any other thread exists.
        Ok(path) => unsafe { std::env::set_var("FONTCONFIG_FILE", path) },
        Err(error) => eprintln!("fontconfig aliases unavailable: {error:#}"),
    }
}

#[cfg(not(target_os = "linux"))]
pub fn init() {}

#[cfg(target_os = "linux")]
fn write_config() -> anyhow::Result<std::path::PathBuf> {
    use anyhow::Context as _;

    let dir = std::env::var_os("XDG_RUNTIME_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("neuedit");
    let path = dir.join("fonts.conf");
    // Written once per login session: asking fontconfig costs more than a startup can spare.
    if path.exists() {
        return Ok(path);
    }
    let sans = japanese_family("sans-serif").unwrap_or_else(|| "Noto Sans CJK JP".into());
    let serif = japanese_family("serif").unwrap_or_else(|| "Noto Serif CJK JP".into());
    let mono = japanese_family("monospace").unwrap_or_else(|| "Noto Sans Mono CJK JP".into());
    // Keep a configuration the user chose for this process.
    let base = std::env::var("FONTCONFIG_FILE")
        .ok()
        .filter(|file| std::path::Path::new(file) != path)
        .unwrap_or_else(|| "/etc/fonts/fonts.conf".into());

    let mut aliases = String::new();
    for (families, target) in [
        (
            &[
                "system-ui",
                "-apple-system",
                "BlinkMacSystemFont",
                "ui-sans-serif",
            ][..],
            &sans,
        ),
        (&["ui-serif"][..], &serif),
        (&["ui-monospace"][..], &mono),
    ] {
        for family in families {
            aliases.push_str(&format!(
                "  <match target=\"pattern\">\n    <test name=\"family\"><string>{}</string></test>\n    \
                 <edit name=\"family\" mode=\"prepend\" binding=\"strong\"><string>{}</string></edit>\n  </match>\n",
                xml_escape(family),
                xml_escape(target),
            ));
        }
    }
    let config = format!(
        "<?xml version=\"1.0\"?>\n<!DOCTYPE fontconfig SYSTEM \"urn:fontconfig:fonts.dtd\">\n\
         <!-- Written by Neu Edit for its own process; see src/fonts.rs. -->\n<fontconfig>\n  \
         <include ignore_missing=\"no\">{}</include>\n{aliases}</fontconfig>\n",
        xml_escape(&base),
    );
    std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
    // Write to a temporary name first, so a concurrent start never reads half a file.
    let partial = dir.join(format!("fonts.conf.{}", std::process::id()));
    std::fs::write(&partial, config).with_context(|| format!("writing {}", partial.display()))?;
    std::fs::rename(&partial, &path).with_context(|| format!("renaming to {}", path.display()))?;
    Ok(path)
}

/// The family fontconfig picks for `generic` in Japanese text, through `fc-match`.
#[cfg(target_os = "linux")]
fn japanese_family(generic: &str) -> Option<String> {
    let output = std::process::Command::new("fc-match")
        .args(["-f", "%{family[0]}", &format!("{generic}:lang=ja")])
        .output()
        .ok()?;
    let family = String::from_utf8(output.stdout).ok()?.trim().to_owned();
    (output.status.success() && !family.is_empty()).then_some(family)
}

#[cfg(target_os = "linux")]
fn xml_escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    #[test]
    fn escapes_xml_special_characters() {
        assert_eq!(
            super::xml_escape(r#"A&B <"C">"#),
            "A&amp;B &lt;&quot;C&quot;&gt;"
        );
    }
}
