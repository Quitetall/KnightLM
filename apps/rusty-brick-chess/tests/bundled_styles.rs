//! The page's stylesheets and fonts ship in public/ as deploy.sh copies them, and
//! every font the stylesheets name is a real woff2 with its licence beside it.
use std::path::{Path, PathBuf};

fn frontend() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("frontend")
}

fn files(dir: &Path) -> Vec<String> {
    let mut out: Vec<String> = std::fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    out.sort();
    out
}

#[test]
fn public_copies_match_sources() {
    let root = frontend();
    let a = std::fs::read(root.join("index.html")).unwrap();
    let p = std::fs::read(root.join("public/index.html")).unwrap();
    assert!(
        a == p,
        "public/index.html differs from index.html; run deploy.sh"
    );
    for dir in ["styles", "fonts"] {
        let src = files(&root.join(dir));
        let public = files(&root.join("public").join(dir));
        assert_eq!(src, public, "public/{dir} lists different files from {dir}");
        for name in src {
            let a = std::fs::read(root.join(dir).join(&name)).unwrap();
            let p = std::fs::read(root.join("public").join(dir).join(&name)).unwrap();
            assert!(a == p, "public/{dir}/{name} differs from {dir}/{name}");
        }
    }
}

#[test]
fn index_links_every_stylesheet() {
    let root = frontend();
    let index = std::fs::read_to_string(root.join("index.html")).unwrap();
    for name in files(&root.join("styles")) {
        let href = format!("./styles/{name}");
        assert!(index.contains(&href), "index.html does not link {href}");
    }
}

#[test]
fn every_named_font_is_bundled_woff2_with_a_licence() {
    let root = frontend();
    let css = std::fs::read_to_string(root.join("styles/fonts.css")).unwrap();
    let urls: Vec<&str> = css
        .split("url(../fonts/")
        .skip(1)
        .map(|rest| rest.split(')').next().unwrap())
        .collect();
    assert!(
        urls.len() >= 10,
        "fonts.css names only {} files",
        urls.len()
    );
    for name in &urls {
        let bytes = std::fs::read(root.join("fonts").join(name))
            .unwrap_or_else(|e| panic!("fonts/{name}: {e}"));
        assert!(bytes.starts_with(b"wOF2"), "fonts/{name} is not woff2");
    }
    let fonts = files(&root.join("fonts"));
    for family in [
        "Archivo",
        "IBMPlexMono",
        "InstrumentSans",
        "SchibstedGrotesk",
        "SourceSerif4",
    ] {
        let licence = format!("{family}-OFL.txt");
        assert!(fonts.contains(&licence), "fonts/{licence} is missing");
        let text = std::fs::read_to_string(root.join("fonts").join(&licence)).unwrap();
        assert!(
            text.contains("SIL Open Font License"),
            "{licence} is not the OFL"
        );
    }
    // Nothing unreferenced rides along.
    for name in fonts.iter().filter(|n| n.ends_with(".woff2")) {
        assert!(
            urls.contains(&name.as_str()),
            "fonts/{name} is not used by fonts.css"
        );
    }
}
