//! Reads every texture in the user's install (`game/data/textures`, git-ignored), if present:
//! all 2,095 `.sst` containers and 31 `.tga` images must parse exactly, every level of every
//! frame, and their pixels must be readable.

use std::{fs, path::PathBuf};

#[test]
fn every_texture_parses() {
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../game/data/textures");
    let Ok(entries) = fs::read_dir(&folder) else {
        eprintln!("no game/data/textures; skipping");
        return;
    };
    let (mut containers, mut images, mut plain) = (0, 0, 0);
    for path in entries.flatten().map(|e| e.path()) {
        let bytes = fs::read(&path).unwrap();
        let name = path.display();
        match path.extension().and_then(|e| e.to_str()) {
            Some("sst") => {
                let sst = texture::Sst::parse(&bytes).unwrap_or_else(|e| panic!("{name}: {e:?}"));
                for frame in 0..sst.frames {
                    for level in 0..sst.levels {
                        let image = sst.image(frame, level);
                        let _ = image.rgba(image.width - 1, image.height - 1);
                        images += 1;
                    }
                }
                containers += 1;
            }
            Some("tga") => {
                let image = texture::parse_tga(&bytes).unwrap_or_else(|e| panic!("{name}: {e:?}"));
                let _ = image.rgba(0, 0);
                plain += 1;
            }
            _ => {}
        }
    }
    eprintln!("{containers} containers holding {images} images, and {plain} plain images");
    assert_eq!((containers, plain), (2095, 31));
}
