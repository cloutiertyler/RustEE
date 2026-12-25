//! The gallery (`cargo gallery`, `--gallery`): one of every unit class of a kind, on a flat map
//! in a grid, drawn through the scene as the game draws it and written to BMPs, for looking at
//! every model at once. A text file beside each page names the class in each cell.
//!
//! The grid runs along the screen: a cell's column steps one tile up both map axes from the
//! last (screen right in the original's top-down view), and a row steps two tiles up x and two
//! down y (screen down, twice as far because the camera's 30 degree pitch halves the ground's
//! depth on screen and models stand up into the cell above).

use crate::scene;

const USAGE: &str = "usage: empire-earth --gallery KIND --capture OUT.bmp \
                     [--renderer software|opengl|metal] [--epoch N] [--civ NAME] [--players 1|2] \
                     [--animation N]\n\
                     KIND: buildings, resources, land, ships, aircraft, heroes, walls\n\
                     N: the graphic's animation, 0 to 13, at its first frame, with its own \
                     model and texture (the walls' 3, 6, 9, 10 and 11 are their looks)";

/// Cells across and down a page.
const COLUMNS: u32 = 6;
const ROWS: u32 = 4;
/// The page's size in pixels.
const WIDTH: u32 = 1600;
const HEIGHT: u32 = 1200;
/// Pages a kind is drawn on at most.
const PAGES_MAX: u32 = 64;
const _: () = assert!(COLUMNS * ROWS * PAGES_MAX >= 1536, "every class of a kind fits");
const _: () = assert!(WIDTH * 3 == HEIGHT * 4, "a 4:3 page, as the rows are spaced for");

/// The players' colours: blue for player 1, red for player 2.
const COLOURS: [[f32; 3]; 2] = [[0.15, 0.35, 1.0], [0.9, 0.1, 0.1]];

/// What to draw: the kind's families, and the filters.
struct Asked {
    kind: String,
    output: String,
    renderer: Option<crate::preferences::Renderer>,
    epoch: Option<i32>,
    civ: Option<String>,
    players: u8,
    animation: Option<u8>,
}

/// The `dbfamily` ids (`cargo db show dbfamily`) of each kind; land units are every family the
/// others leave, but for none (0) and the placeholder (51).
fn families(kind: &str) -> Option<&'static [i32]> {
    let found: &'static [i32] = match kind {
        "buildings" => &[3, 37, 46],
        "walls" => &[44],
        "resources" => &[1, 17, 18, 22, 35],
        "ships" => &[7, 9, 21, 47, 50],
        "aircraft" => &[5, 16, 20, 24, 42],
        "heroes" => &[6, 8],
        "land" => &[],
        _ => return None,
    };
    assert!(found.len() <= 5, "a few families a kind");
    assert!(!found.contains(&0) && !found.contains(&51), "never the empty families");
    Some(found)
}

/// Whether family `family` is drawn for `kind`.
fn in_kind(kind: &str, family: i32) -> bool {
    let named = families(kind).expect("checked on parsing");
    let others = ["buildings", "walls", "resources", "ships", "aircraft", "heroes"];
    let shown = if kind == "land" {
        family > 0
            && family != 51
            && others.iter().all(|k| !families(k).expect("a kind").contains(&family))
    } else {
        named.contains(&family)
    };
    assert!(others.len() == 6, "the six named kinds and land");
    assert!(!shown || family > 0, "never the empty family");
    assert!(!shown || family != 51, "never the placeholder family");
    shown
}

fn parse(arguments: &[String]) -> Result<Asked, String> {
    let mut asked = Asked {
        kind: String::new(),
        output: String::new(),
        renderer: None,
        epoch: None,
        civ: None,
        players: 1,
        animation: None,
    };
    let mut rest = arguments.iter();
    while let Some(word) = rest.next() {
        let value = rest.next().ok_or(USAGE)?.clone();
        match word.as_str() {
            "--gallery" => asked.kind = value,
            "--capture" => asked.output = value,
            "--renderer" => {
                let named = crate::preferences::Renderer::named(&value);
                asked.renderer = Some(named.ok_or("--renderer takes software, opengl or metal")?);
            }
            "--epoch" => asked.epoch = Some(value.parse().map_err(|_| USAGE)?),
            "--civ" => asked.civ = Some(value.to_lowercase()),
            "--players" => asked.players = value.parse().map_err(|_| USAGE)?,
            "--animation" => {
                let kept = |n: u8| game::animation::GRAPHIC_INDEX.iter().position(|g| *g == n);
                let place = value.parse().ok().and_then(kept).and_then(|p| u8::try_from(p).ok());
                asked.animation = Some(place.ok_or(USAGE)?);
            }
            _ => return Err(USAGE.to_owned()),
        }
    }
    if families(&asked.kind).is_none()
        || asked.output.is_empty()
        || !(1..=2).contains(&asked.players)
    {
        return Err(USAGE.to_owned());
    }
    assert!(!asked.output.is_empty(), "somewhere to write");
    assert!((1..=2).contains(&asked.players), "one or two players");
    assert!(families(&asked.kind).is_some(), "a kind the gallery knows");
    assert!(asked.civ.as_ref().is_none_or(|c| *c == c.to_lowercase()), "matched in lower case");
    Ok(asked)
}

/// A class in the gallery: its id, name and footprint in tiles.
struct Shown {
    class: u32,
    name: String,
    tiles: u32,
}

/// Every class of the asked kind with a graphic, in id order.
fn classes(root: &std::path::Path, asked: &Asked) -> Result<Vec<Shown>, String> {
    let objects = std::fs::read(root.join("game/data/db/dbobjects.dat"))
        .map_err(|e| format!("dbobjects: {e}"))?;
    let table = db::Table::parse(&objects, db::generated::dbobjects::RECORD_BYTES)
        .map_err(|e| format!("{e:?}"))?;
    let mut shown = Vec::new();
    for class in 0..table.count() {
        let Some(row) = table.record(class).and_then(db::generated::dbobjects::Row::new) else {
            continue;
        };
        let name = String::from_utf8_lossy(row.name()).into_owned();
        let civ = asked.civ.as_ref().is_none_or(|c| name.to_lowercase().contains(c.as_str()));
        if row.graphic() < 0 || !in_kind(&asked.kind, row.family()) || !civ {
            continue;
        }
        if asked.epoch.is_some_and(|e| e != row.epoch()) {
            continue;
        }
        let tiles = u32::try_from(row.tile_size()).unwrap_or(1).clamp(1, 8);
        shown.push(Shown { class, name, tiles });
    }
    assert!(shown.windows(2).all(|w| w[0].class < w[1].class), "in id order");
    assert!(shown.iter().all(|s| (1..=8).contains(&s.tiles)), "bounded footprints");
    assert!(shown.len() <= table.count() as usize, "a class a record at most");
    assert!(shown.iter().all(|s| s.class < table.count()), "classes the table holds");
    Ok(shown)
}

/// Draws the kind's classes, a page at a time; returns what was written.
pub fn run(arguments: &[String]) -> Result<String, String> {
    let asked = parse(arguments)?;
    let root = std::path::Path::new(".");
    let shown = classes(root, &asked)?;
    if shown.is_empty() {
        return Err(format!("no classes of kind {}", asked.kind));
    }
    let per_page = (COLUMNS * ROWS) as usize;
    assert!(per_page > 0 && per_page <= 64, "a page holds a few cells");
    let pages = u32::try_from(shown.len().div_ceil(per_page)).map_err(|_| "too many")?;
    if pages > PAGES_MAX {
        return Err(format!("{pages} pages; give --epoch or --civ"));
    }
    let renderer = crate::renderer::chosen(root, asked.renderer);
    let mut written = Vec::new();
    for (page, cells) in (1u32..).zip(shown.chunks(per_page)) {
        let stem = asked.output.strip_suffix(".bmp").unwrap_or(&asked.output);
        let path = if pages == 1 { stem.to_owned() } else { format!("{stem}-{page}") };
        let drawn = draw_page(root, (cells, asked.players, asked.animation), renderer, &path)?;
        written.push(format!("{path}.bmp ({drawn} of {} drawn)", cells.len()));
    }
    assert!(written.len() == pages as usize, "a line a page");
    assert!(pages >= 1, "a page at least");
    assert!(shown.len() <= pages as usize * per_page, "every class on a page");
    Ok(written.join("\n"))
}

/// The grid's spacing in tiles: the largest footprint and a margin.
fn spacing(cells: &[Shown]) -> u32 {
    let largest = cells.iter().map(|s| s.tiles).max().unwrap_or(1);
    let spacing = (largest + 1).clamp(3, 5);
    assert!((3..=5).contains(&spacing), "a bounded spacing");
    assert!(spacing > largest.min(4), "room around all but the largest");
    assert!(!cells.is_empty() || largest == 1, "no footprint without cells");
    spacing
}

/// Cell `n`'s tile, with `spacing` tiles a step, on a map of the side [`map_side`] gives.
fn cell_tile(n: u32, spacing: u32) -> (u32, u32) {
    assert!(n < COLUMNS * ROWS, "a cell of the page");
    let (row, column) = (n / COLUMNS, n % COLUMNS);
    let x = spacing * (1 + column + 2 * row);
    let y = spacing * (2 * ROWS + column - 2 * row);
    assert!(x < map_side(spacing) && y < map_side(spacing), "on the map");
    assert!(x >= spacing && y >= spacing, "a margin from the map's edges");
    (x, y)
}

fn map_side(spacing: u32) -> u32 {
    let side = spacing * (COLUMNS + 2 * ROWS + 3);
    assert!(side <= 512, "a map `scenario::blank` writes");
    assert!(side >= 8, "a map at least eight tiles across");
    side
}

/// Writes a flat map of `side` tiles to a temporary scenario and returns its path.
pub(crate) fn flat_map(side: u32) -> Result<String, String> {
    let scratch_bytes = scenario::blank::scratch_bytes(side, side).map_err(|e| format!("{e:?}"))?;
    let mut scratch = vec![0u8; scratch_bytes as usize];
    let mut out = vec![0u8; scratch.len() * 2 + 4096];
    let length = scenario::blank::scenario(
        b"gallery",
        ((side, side), 3, 1),
        &|_, _| 0,
        &mut scratch,
        &mut out,
    )
    .map_err(|e| format!("map: {e:?}"))?;
    out.truncate(length as usize);
    // Its own name for each process: tests draw on maps of one size side by side.
    let name = format!("empire-earth-gallery-{side}-{}.scn", std::process::id());
    let path = std::env::temp_dir().join(name);
    std::fs::write(&path, &out).map_err(|e| format!("{}: {e}", path.display()))?;
    assert!(length > 0, "a file written");
    assert!(path.extension().is_some_and(|e| e == "scn"), "a scenario file");
    assert!(side >= 8, "a map");
    assert_eq!(out.len(), length as usize, "the whole scenario written");
    Ok(path.to_string_lossy().into_owned())
}

/// Draws one page of `cells` to `path.bmp`, with its key in `path.txt`; returns the classes
/// that had models.
fn draw_page(
    root: &std::path::Path,
    (cells, players, animation): (&[Shown], u8, Option<u8>),
    renderer: crate::preferences::Renderer,
    path: &str,
) -> Result<u32, String> {
    let step = spacing(cells);
    let scenario = flat_map(map_side(step))?;
    let mut world = scene::World::load(root, &scenario)?;
    let identity = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];
    let found = (0u32..)
        .zip(cells)
        .map(|(n, s)| {
            let (x, y) = cell_tile(n, step);
            let owner = if players == 2 && (n / COLUMNS + n) % 2 == 1 { 2 } else { 1 };
            (s.class, owner, x, y, identity, n)
        })
        .collect();
    let mut colours = vec![[1.0f32; 3]; 17];
    colours[1..3].copy_from_slice(&COLOURS);
    assert!(colours[1] != colours[2], "the two players told apart");
    let mut units = scene::Units::placing(root, found, colours, &[])?;
    if let Some(animation) = animation {
        play(root, cells, animation, &mut units)?;
    }
    write_key(cells, &units.ids, path)?;
    let pixels = render(&mut world, &units, (step, renderer))?;
    let mut rgb: Vec<[u8; 3]> = pixels
        .iter()
        .map(|c| {
            let [_, r, g, b] = c.to_be_bytes();
            [r, g, b]
        })
        .collect();
    let image = view::Image { width: WIDTH, height: HEIGHT, pixels: &mut rgb };
    let mut file = vec![0u8; view::bmp_bytes(WIDTH, HEIGHT) as usize];
    assert_eq!(view::write_bmp(&image, &mut file), file.len(), "the whole file");
    std::fs::write(format!("{path}.bmp"), &file).map_err(|e| format!("{path}.bmp: {e}"))?;
    let _ = std::fs::remove_file(&scenario);
    assert!(units.placed.len() <= cells.len(), "a unit a cell at most");
    assert!(units.ids.iter().all(|n| (*n as usize) < cells.len()), "ids are cells");
    assert!((3..=5).contains(&step), "the spacing chosen");
    Ok(u32::try_from(units.placed.len()).expect("a page's cells"))
}

/// Stands every placed unit on the first frame of the animation kept at `animation`, with the
/// model its graphic plays it with (`scene::Units::animated`).
fn play(
    root: &std::path::Path,
    cells: &[Shown],
    animation: u8,
    units: &mut scene::Units,
) -> Result<(), String> {
    assert!(usize::from(animation) < game::animation::ANIMATIONS, "a kept animation");
    assert_eq!(units.placed.len(), units.ids.len(), "a cell each");
    let read = |name: &str| {
        std::fs::read(root.join("game/data/db").join(name)).map_err(|e| format!("{name}: {e}"))
    };
    let mut classes = vec![game::classes::Class::default(); game::classes::CLASS_COUNT_MAX];
    game::classes::load(&read("dbobjects.dat")?, &mut classes).map_err(|e| format!("{e:?}"))?;
    game::animation::load(&read("dbgraphics.dat")?, &mut classes).map_err(|e| format!("{e:?}"))?;
    for at in 0..units.placed.len() {
        let class = cells[units.ids[at] as usize].class as usize;
        let playing = classes[class].animations[usize::from(animation)];
        let model = units.animated(units.placed[at].model, animation);
        (units.placed[at].model, units.placed[at].frame) = (model, u32::from(playing.start));
    }
    Ok(())
}

/// Writes the page's key: each cell's row, column, class id and name, and whether it drew.
fn write_key(cells: &[Shown], drawn: &[u32], path: &str) -> Result<(), String> {
    let mut key = String::from("row\tcolumn\tclass\tname\tdrawn\n");
    for (n, shown) in (0u32..).zip(cells) {
        let model = if drawn.contains(&n) { "yes" } else { "no model" };
        let (row, column) = (n / COLUMNS + 1, n % COLUMNS + 1);
        key.push_str(&format!("{row}\t{column}\t{}\t{}\t{model}\n", shown.class, shown.name));
    }
    assert!(key.lines().count() == cells.len() + 1, "a line a cell and the header");
    assert!(drawn.len() <= cells.len(), "drawn cells are cells");
    assert!(!path.is_empty(), "somewhere to write");
    std::fs::write(format!("{path}.txt"), key).map_err(|e| format!("{path}.txt: {e}"))
}

/// One frame of the page through the scene, as `crate::renderer::bench_scene` draws one.
fn render(
    world: &mut scene::World,
    units: &scene::Units,
    (step, renderer): (u32, crate::preferences::Renderer),
) -> Result<Vec<u32>, String> {
    let colours = world.colours.clone();
    let loaded = scene::Textures::load(std::path::Path::new("."), world);
    let levels = loaded.level_textures();
    let textures = loaded.textures(&levels);
    let sets = loaded.sets(&textures);
    let models = scene::models_of(units);
    let image_levels = scene::image_level_textures(units);
    let images = scene::textures_of(units, &image_levels);
    let shown = scene::Models::of(&models, &images, Some(units));
    let (shading, water) = (world.shading.clone(), world.water_state());
    let map = world.map()?;
    let tints = scene::tints(&map, &shading);
    // The grid's middle, and a zoom that fits its columns across the page.
    #[allow(clippy::cast_precision_loss, reason = "small grids")]
    let (centre, zoom) = {
        let s = step as f32;
        let (c, r) = ((COLUMNS - 1) as f32 / 2.0, (ROWS - 1) as f32 / 2.0);
        let centre = (s * (1.0 + c + 2.0 * r) + 0.5, s * (2.0 * ROWS as f32 + c - 2.0 * r) + 0.5);
        (centre, (COLUMNS as f32 + 0.6) * s * core::f32::consts::SQRT_2 / (2.0 * 800.0 * 0.008_418))
    };
    let camera = view::scene::Camera::top_down((centre.0, centre.1, 0.0), zoom);
    let mut frame = scene::Frame::with_water(WIDTH, HEIGHT, water);
    let drawn = crate::renderer::attach(&mut frame, renderer, (WIDTH, HEIGHT), (None, false));
    let mut pixels = vec![0u32; (WIDTH * HEIGHT) as usize];
    frame.set_clock(std::time::Duration::ZERO);
    let size = (WIDTH, HEIGHT);
    frame.draw(&map, (&colours, &tints), (&sets, Some(&shown)), &camera, size, &mut pixels);
    frame.wait();
    let read = frame.read(&mut pixels);
    assert_eq!(read, drawn.is_gpu(), "a GPU's frame read back");
    assert!(zoom > 0.0 && zoom.is_finite(), "a positive zoom");
    assert!(centre.0.is_finite() && centre.1.is_finite(), "a point to look at");
    assert_eq!(pixels.len(), (WIDTH * HEIGHT) as usize, "a whole page");
    Ok(pixels)
}

#[cfg(test)]
mod tests {
    /// Every model the game loads for a set of real scenarios (Waterloo, Hastings and a
    /// tutorial), and for every class of every kind the gallery draws, finds a
    /// texture for each material that names one: the graphic's texture, or the model's own
    /// names where the graphic has none. (A few models name none at all, a camera, dummies and a
    /// runway, most of which the game never draws: `scene::Units::modelless`.) It loads them as the scene does (`scene::Units`) and
    /// requires `missing` to be empty. Skipped without the user's game files.
    #[test]
    fn every_loaded_model_finds_its_textures() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        if !root.join("game/data/db").exists() || !root.join("game/campaigns").exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let campaigns = root.join("game/campaigns");
        let scenarios = [
            "EETheBritish/scenarios/een1ve1s_the battle of waterloo.scn",
            "EETheBritish/scenarios/een1ve1s_the battle of hastings.scn",
            "EELearningCampaign/scenarios/een1ve1s_building up.scn",
        ];
        let mut missing = std::collections::BTreeSet::new();
        let mut loaded = 0usize;
        for scenario in scenarios {
            let path = campaigns.join(scenario);
            let units = crate::scene::Units::from_path(&root, path.to_str().unwrap()).unwrap();
            assert!(!units.placed.is_empty(), "{scenario} places units");
            loaded += units.files.len();
            missing.extend(units.missing);
        }
        for kind in ["buildings", "resources", "land", "ships", "aircraft", "heroes", "walls"] {
            let asked = super::parse(&words(&["--gallery", kind, "--capture", "x.bmp"])).unwrap();
            let shown = super::classes(&root, &asked).unwrap();
            let found = (0u32..).zip(&shown).map(|(n, s)| (s.class, 1, n, n, IDENTITY, n));
            let colours = vec![[1.0f32; 3]; 17];
            let units = crate::scene::Units::placing(&root, found.collect(), colours, &[]).unwrap();
            loaded += units.files.len();
            missing.extend(units.missing);
        }
        eprintln!("{loaded} models loaded, {} missing a texture", missing.len());
        assert!(loaded > 500, "the kinds hold most of the game's models");
        assert!(missing.is_empty(), "models with no texture found: {missing:#?}");
    }

    const IDENTITY: [f32; 9] = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];

    fn words(parts: &[&str]) -> Vec<String> {
        parts.iter().map(|p| (*p).to_owned()).collect()
    }
}
