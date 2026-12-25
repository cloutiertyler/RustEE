//! What the campaign screen (form 33, `notes/interface.md` 11) shows beyond its form's data, as
//! `EEUIECSSEFormOpen` (005c100c) and the filler it calls (`FUN_005c11b7`) set it: the
//! campaign's own background picture full-screen behind the controls, the difficulty label and
//! combo box (hidden in the data, enabled in code, the combo filled with three strings and set
//! to the difficulty kept at `DAT_009193f0`), and the progress label (hidden unless a scenario
//! has been completed).

/// The difficulty label and combo box (form indexes 5 and 6; the progress label is 3118, index
/// 10, "CS Campaign Progress Label", see [`progress_text`]).
pub const DIFFICULTY_LABEL: u32 = 2956;
pub const DIFFICULTY_COMBO: u32 = 2957;
/// The combo's three strings, easiest first, in the order the filler adds them (the words at
/// 008308a0 in `Empire Earth.exe`).
pub const DIFFICULTY_STRINGS: [u32; 3] = [0x763d, 0x7628, 0x763e];
/// The progress label's texts: completed of all (formatted with the two counts), all done.
pub const PROGRESS_STRING: u32 = 0x7c3d;
pub const ALL_DONE_STRING: u32 = 0x7c3e;
/// The progress label (form index 10, hidden in the data; the filler shows it once a scenario is
/// completed).
pub const PROGRESS_LABEL: u32 = 3118;
/// What a completed scenario's line carries after its name and a space (`GetCompletedText`
/// 005c1a28: the space at 008a4d8c, then string 0x7c3f).
pub const COMPLETED_STRING: u32 = 0x7c3f;

/// A decoded picture: `width × height` pixels, `0xffRRGGBB`, row by row from the top.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u32>,
}

impl Picture {
    /// Decodes a JPEG file as the engine does (`texture::jpeg`).
    pub fn decode(bytes: &[u8]) -> Result<Picture, String> {
        let frame = texture::jpeg::frame(bytes).map_err(|e| format!("{e:?}"))?;
        let mut coefficients = vec![0i16; texture::jpeg::coefficient_count(&frame) as usize];
        let mut pixels = vec![0u32; (frame.width * frame.height) as usize];
        texture::jpeg::decode(bytes, &mut coefficients, &mut pixels)
            .map_err(|e| format!("{e:?}"))?;
        let made = Picture { width: frame.width, height: frame.height, pixels };
        assert_eq!(made.pixels.len(), (made.width * made.height) as usize, "every pixel");
        assert!(made.pixels.iter().all(|p| p >> 24 == 0xff), "opaque");
        Ok(made)
    }

    /// Reads a plain `.tga` file (`texture::parse_tga`: uncompressed, 24 or 32 bits, rows from
    /// the bottom), its texels as `0xAARRGGBB` from the top row down.
    pub fn decode_tga(bytes: &[u8]) -> Result<Picture, String> {
        let image = texture::parse_tga(bytes).map_err(|e| format!("{e:?}"))?;
        let pixels: Vec<u32> = (0..image.height)
            .flat_map(|y| (0..image.width).map(move |x| (x, y)))
            .map(|(x, y)| u32::from_be_bytes(image.rgba(x, y)).rotate_right(8))
            .collect();
        let made = Picture { width: image.width, height: image.height, pixels };
        assert_eq!(made.pixels.len(), (made.width * made.height) as usize, "every pixel");
        assert!(made.width >= 1 && made.height >= 1, "a picture");
        Ok(made)
    }

    /// The picture as the form's underlay (`crate::hud::Hud::draw_over`), drawn over the
    /// whole screen, stretched to it, after the form's own backgrounds and before its controls
    /// **[likely: the engine adds it to the form as a full background (`UIBFull`) as the form
    /// opens, and the shipped pictures are the screen's 4:3; not compared with the original]**.
    pub fn view(&self) -> view::interface::Picture<'_> {
        assert_eq!(self.pixels.len(), (self.width * self.height) as usize, "every pixel");
        assert!(self.width >= 1 && self.height >= 1, "a picture");
        view::interface::Picture { width: self.width, height: self.height, texels: &self.pixels }
    }
}

/// What the progress label shows for `completed` of `total` scenarios: nothing before the
/// first is completed (the filler hides it), "all done" when every one is, else the count
/// (`FUN_005c11b7`: hidden when the completed list is empty, 0x7c3e when it is as long as the
/// campaign's list, else 0x7c3d formatted with the completed count and then the total).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Progress {
    Hidden,
    Counted(u32, u32),
    AllDone,
}

pub fn progress(completed: u32, total: u32) -> Progress {
    assert!(total < 1 << 20, "a list's lines");
    let shown = if completed == 0 {
        Progress::Hidden
    } else if completed == total {
        Progress::AllDone
    } else {
        Progress::Counted(completed, total)
    };
    assert!(completed > 0 || shown == Progress::Hidden, "nothing completed shows nothing");
    shown
}

/// `template` with its `%d` (or `%u`, `%i`) conversions replaced by `values` in order, as the
/// game's `sprintf` fills the progress string.
pub fn format(template: &str, values: &[u32]) -> String {
    let mut out = String::with_capacity(template.len() + 16);
    let mut next = values.iter();
    let mut chars = template.chars().peekable();
    for _ in 0..template.len() {
        let Some(c) = chars.next() else { break };
        if c != '%' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('d' | 'u' | 'i') => {
                out.push_str(&next.next().map_or(String::new(), u32::to_string))
            }
            Some('%') => out.push('%'),
            Some(other) => {
                out.push('%');
                out.push(other);
            }
            None => out.push('%'),
        }
    }
    assert!(out.len() <= template.len() + 10 * values.len(), "a value's digits at most");
    assert!(template.is_empty() || !out.is_empty() || template == "%", "text kept");
    out
}

/// The progress label's text for `shown` from the language DLL, `None` while it is hidden.
pub fn progress_text(dll: Option<&[u8]>, shown: Progress) -> Option<String> {
    let text = match shown {
        Progress::Hidden => return None,
        Progress::AllDone => crate::message_box::string(dll, ALL_DONE_STRING),
        Progress::Counted(completed, total) => {
            format(&crate::message_box::string(dll, PROGRESS_STRING), &[completed, total])
        }
    };
    assert!(text.len() < 1024, "a line");
    assert!(shown != Progress::Hidden, "shown");
    Some(text)
}

/// The difficulty combo's text for `difficulty` (0 easiest), from the language DLL.
pub fn difficulty_text(dll: Option<&[u8]>, difficulty: u8) -> String {
    let index = usize::from(difficulty.min(2));
    let text = crate::message_box::string(dll, DIFFICULTY_STRINGS[index]);
    assert!(index < DIFFICULTY_STRINGS.len(), "one of three");
    assert!(text.len() < 1024, "a short word");
    text
}

#[cfg(test)]
mod tests {
    /// The progress label hides before the first scenario is done, counts in between, and says
    /// all done at the end; the counts fill the string's conversions in order.
    #[test]
    fn progress_follows_the_filler() {
        use super::Progress;
        assert_eq!(super::progress(0, 8), Progress::Hidden);
        assert_eq!(super::progress(3, 8), Progress::Counted(3, 8));
        assert_eq!(super::progress(8, 8), Progress::AllDone);
        assert_eq!(super::format("%d of %d done", &[3, 8]), "3 of 8 done");
        assert_eq!(super::format("100%%", &[]), "100%");
    }

    /// The user's five campaign backgrounds decode, one of them progressive, each 1024 × 768;
    /// and the language DLL names the three difficulties.
    #[test]
    fn the_users_backgrounds_decode() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        if !root.join(crate::campaigns::FOLDER).exists() {
            eprintln!("no campaigns; skipping");
            return;
        }
        for name in ["EETheGreeks", "EETheBritish", "EETheGermans", "EETheFuture"] {
            let campaign = crate::campaigns::Campaign::load(&root, name).unwrap();
            let picture = campaign.background().unwrap();
            assert_eq!((picture.width, picture.height), (1024, 768), "{name}");
            let mean = picture.pixels.iter().map(|p| u64::from(p & 0xff)).sum::<u64>()
                / u64::from(picture.width * picture.height);
            assert!((16..240).contains(&mean), "{name}: a picture, not a flat field ({mean})");
        }
        let dll = crate::hud::language(&root);
        for difficulty in 0..3 {
            let text = super::difficulty_text(dll.as_deref(), difficulty);
            eprintln!("difficulty {difficulty}: {text}");
            assert!(dll.is_none() || !text.is_empty(), "a word for each");
        }
        let progress = crate::message_box::string(dll.as_deref(), super::PROGRESS_STRING);
        eprintln!("progress: {progress}");
    }

    /// The progress label's edges: nothing completed is hidden even in an empty campaign, more
    /// completed than there are scenarios counts rather than ending, and hidden shows no text.
    #[test]
    fn the_progress_label_at_the_edges() {
        use super::Progress;
        assert_eq!(super::progress(0, 0), Progress::Hidden);
        assert_eq!(super::progress(1, 1), Progress::AllDone);
        assert_eq!(super::progress(9, 8), Progress::Counted(9, 8));
        assert_eq!(super::progress_text(None, Progress::Hidden), None);
        assert!(super::progress_text(None, Progress::AllDone).is_some());
    }

    /// `sprintf`'s conversions as the string uses them: `%d`, `%u` and `%i` take the values in
    /// order, a conversion past the values gives nothing, `%%` is a percent sign, any other
    /// `%x` stays as written, and a trailing `%` stays.
    #[test]
    fn format_fills_conversions_in_order() {
        assert_eq!(super::format("%u/%i", &[2, 5]), "2/5");
        assert_eq!(super::format("%d and %d", &[7]), "7 and ");
        assert_eq!(super::format("%s %d", &[1]), "%s 1");
        assert_eq!(super::format("50%", &[]), "50%");
        assert_eq!(super::format("", &[1]), "");
        assert_eq!(super::format("no conversions", &[1, 2]), "no conversions");
        assert_eq!(super::format("%d", &[u32::MAX]), "4294967295");
    }

    /// The difficulty combo has three words, easiest first; a difficulty past the hardest reads
    /// as the hardest; the label controls are the form's indexes 5 and 6.
    #[test]
    fn the_difficulty_words_clamp_at_the_hardest() {
        assert_eq!(super::difficulty_text(None, 200), super::difficulty_text(None, 2));
        assert_eq!(super::DIFFICULTY_STRINGS.len(), 3);
        let distinct: std::collections::BTreeSet<u32> =
            super::DIFFICULTY_STRINGS.into_iter().collect();
        assert_eq!(distinct.len(), 3);
        assert_eq!(super::DIFFICULTY_COMBO, super::DIFFICULTY_LABEL + 1);
    }

    /// A background that is not a JPEG is an error, not a picture or a panic.
    #[test]
    fn a_bad_background_is_an_error() {
        assert!(super::Picture::decode(&[]).is_err());
        assert!(super::Picture::decode(b"not a jpeg at all").is_err());
        assert!(super::Picture::decode(&[0xff, 0xd8, 0xff]).is_err(), "cut off");
    }
}
