//! The game's own interface art, read from the player's installed copy of Civilization V.
//!
//! The skin is the Vox Populi Civilopedia's (visual language, "Game art"): the base game's
//! main-menu painting behind the page, the Wonder popup's corner fans in each panel's top
//! corners, and a card's ring - the game's frame for its 64 px icons, with the glass of its
//! round buttons in the ring's hole. None of it is in this binary. It is read at runtime from the game folder the
//! player already has, the way the Civilopedia reads it at build time, so nothing of
//! Firaxis's is redistributed (ADR-0012). Without a readable game, the skin goes without it:
//! the page is plain navy, the panels have no fans, and a card's ring is drawn in code.
//!
//! Read only. Nothing here writes anywhere, so it stands outside the Claimed Folders rule
//! entirely (rule 6) - and it never fails loudly: art that is missing or unreadable is a
//! cosmetic loss, logged and dropped.
//!
//! The format, as `tools/civ5_art.py` in the Civilopedia reads it: an FPK v6 archive is a
//! bounded index followed by uncompressed members. An interface texture is a DDS whose pixels
//! are packed in square blocks, each block placed in the picture by a companion `-index.dds`
//! texture; decoding it straight as a DDS scrambles it. A small texture can be a plain one, its
//! pixels in order and no index beside it.

use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;

/// The pictures this skin borrows from the game, decoded to RGBA.
pub struct GameArt {
    /// The base game's main-menu painting, a statue under a vaulted sky.
    pub backdrop: Option<egui::ColorImage>,
    /// The Wonder popup's top-left and top-right corners, lit to the rim they lie under.
    pub fans: Option<[egui::ColorImage; 2]>,
    /// `IconFrame64`: the game's gold ring for its 64 px icons, its hole black, which the
    /// Civilopedia's cards draw their icons in.
    pub icon_frame: Option<egui::ColorImage>,
    /// `45x45BaseFrame`: the main menu's round button with nothing on it, a glass disc in a
    /// gold frame. Its glass is the ground the emblems are engraved on.
    pub bare_disc: Option<egui::ColorImage>,
    /// The Mods menu's round check (`InstalledPanel.xml`), each state cut to its circle:
    /// unticked at rest, hovered, pressed and disabled, then the same ticked.
    pub round_check: Option<[egui::ColorImage; 8]>,
    /// This release's wonder ([`RELEASE_WONDER`]), cut to the square the main button's face
    /// shows a circle of.
    pub wonder: Option<egui::ColorImage>,
    /// The Freedom ideology's torch, the art of `[ICON_IDEOLOGY_FREEDOM]`, lifted off its disc
    /// ([`torch`]): the mark the Civilopedia's Forum button carries, and the CivFanatics link's
    /// here.
    pub torch: Option<egui::ColorImage>,
}

/// A wonder's painting, the one the game's Wonder Completed popup shows: the texture's name
/// (`Buildings.WonderSplashImage`), and where across it the middle of the cut lies, 0 its
/// left edge and 1 its right.
pub struct WonderPainting {
    pub texture: &'static str,
    pub focus: f32,
}

/// The wonder on the main button's face (owner, 2026-11-30): a circle cut from its painting
/// at the painting's whole height. **Each release shows the next wonder**, in the order of
/// Vox Populi's technology tree - column by column from the oldest, and within a column from
/// the bottom technology to the top:
///
/// 1. the Pyramids - `WonderConceptPyramids.dds` (1.0.0)
/// 2. Stonehenge - `WonderConceptStonehedge.dds` (1.1.0; the druids with their torch, at 0.56)
/// 3. the Statue of Zeus - `WonderConceptTempleZues.dds` (1.2.0; Zeus on his throne, at 0.62)
/// 4. the Mausoleum of Halicarnassus - `WonderMosuleumHalicarnassus.dds` (2.0.0; its colonnade, at 0.5)
/// 5. the Temple of Artemis - `WonderTempleArtemis.dds` (2.1.0 to 2.1.9; the temple in the middle of the top, at 0.66)
/// 6. Petra - `WonderConceptPetra.dds` (2.2.0; the Treasury in the middle, at 0.58)
/// 7. the Colossus - `WonderConceptColossus.dds` (2.3.0 to 2.3.1, this release)
/// 8. the Terracotta Army - `WonderConceptTerracottaArmy.dds`
/// 9. the Hanging Gardens - `WonderConceptHangingGardens.dds`
/// 10. the Great Library - `WonderConceptGreatLibrary.dds`
/// 11. the Great Lighthouse - `WonderConceptGreatLighthouse.dds`
/// 12. the Great Wall - `WonderConceptGreatWall.dds`
/// 13. the Hagia Sophia - `WonderConceptHagiaSophia.dds`
/// 14. the Oracle - `WonderConceptOracle.dds`
/// 15. Machu Picchu - `WonderConceptMachuPicchu.dds`
/// 16. the Alhambra - `WonderConceptAlahambra.dds`
/// 17. Angkor Wat - `WonderConceptAngkorWat.dds`
/// 18. Borobudur - `WonderConceptBorobudur.dds`
/// 19. the Great Mosque of Djenne - `WonderConceptDjennie.dds`
/// 20. Notre Dame - `WonderConceptNotreDame.dds`
/// 21. the Forbidden Palace - `WonderConceptForbiddenPalace.dds`
/// 22. the Leaning Tower of Pisa - `WonderConceptLeaningTower.dds`
/// 23. Himeji Castle - `WonderConceptHimejiCastle.dds`
/// 24. Chichen Itza - `WonderConceptChichenItza.dds`
/// 25. the Globe Theatre - `WonderConceptGlobe.dds`
/// 26. the Red Fort - `WonderConceptRedFort.dds`
/// 27. the Uffizi - `WonderConceptUffizi.dds`
/// 28. the Sistine Chapel - `WonderConceptSistineChapel.dds`
/// 29. the Porcelain Tower - `WonderConceptPorcelainTower.dds`
/// 30. the Taj Mahal - `WonderConceptTajMahal.dds`
/// 31. Neuschwanstein - `WonderConceptNeuschwanstein.dds`
/// 32. the Brandenburg Gate - `WonderConceptBrandenburg.dds`
/// 33. the Eiffel Tower - `WonderConceptEiffelTower.dds`
/// 34. Big Ben - `WonderConceptBigBen.dds`
/// 35. the Louvre - `WonderConceptLouvre.dds`
/// 36. the Kremlin - `WonderConceptKremlin.dds`
/// 37. the Statue of Liberty - `WonderConceptStatueLiberty.dds`
/// 38. the Prora Resort - `WonderConceptProra.dds`
/// 39. Broadway - `WonderConceptBroadway.dds`
/// 40. Cristo Redentor - `WonderConceptChristoRedentor.dds`
/// 41. the Pentagon - `WonderConceptPentagon.dds`
/// 42. the Sydney Opera House - `WonderConceptSydneyOperaHouse.dds`
/// 43. the CN Tower - `WonderConceptCNTower.dds`
/// 44. the Great Firewall - `WonderConceptGreatFirewall.dds`
/// 45. the Hubble Space Telescope - `WonderConceptHubble.dds`
///
/// The game's own wonders only - Vox Populi's are left out (owner, 2026-12-02: they have
/// paintings, but generally worse than the game's): those whose
/// painting Vox Populi ships (`(2) Vox Populi/Assets/Images/WonderSplash`, the Roman Forum the
/// first of them), and its three with no painting (West Point, Slater Mill, the Smithsonian).
/// The Community Patch's three paintings are the game's wonders' (the Great Wall, Notre Dame,
/// Broadway), fixed: those are in. The order is the game's database with Vox Populi loaded -
/// Vox Populi moves some wonders to other technologies - world wonders
/// (`BuildingClasses.MaxGlobalInstances = 1`) by their technology's `GridX`, then `GridY` from
/// the largest (the bottom of the tree), then the buildings' own order (`Buildings.ID`). All are
/// in the game's archives ([`WONDER_ARCHIVES`]), plain DXT1 textures (a few DXT5).
///
/// Like the rest of the game's art it is read from the player's game and never shipped
/// (ADR-0012) - so a face with the painting on it also says the game folder was found.
pub const RELEASE_WONDER: WonderPainting = WonderPainting {
    texture: "WonderConceptColossus.dds",
    // The Colossus over the harbour, boats before it.
    focus: 0.7,
};

/// The archives the wonders' paintings are in, latest layer first: the two expansions', the
/// base game's, and the Wonders of the Ancient World pack's.
const WONDER_ARCHIVES: [&str; 4] = [
    "Expansion2UITextures.fpk",
    "Expansion1UITextures.fpk",
    "UITextures.fpk",
    "AncientWondersTextures.fpk",
];

/// The interface archives, latest layer first: Brave New World's, which Vox Populi requires,
/// then Gods & Kings', then the base game's.
const LAYERS: [&str; 3] = [
    "Expansion2UITextures.fpk",
    "Expansion1UITextures.fpk",
    "UITextures.fpk",
];

impl GameArt {
    /// Whatever of the art `game_root` holds. Each piece is read on its own, so a game
    /// missing one archive still gives the others.
    pub fn read(game_root: &Path) -> Self {
        let dx9 = game_root.join("Resource").join("DX9");
        // The base game's own menu painting: the expansions carry their own paintings under
        // the same name, and the Civilopedia chose this one (`splash_art.py`, `menu.webp`).
        let backdrop = picture(&dx9.join("UITextures.fpk"), "CivilzationVAtlas.dds");
        // The fans from the latest layer that has them: Brave New World's, which Vox Populi
        // requires, over the base game's.
        let fans = ["Expansion2UITextures.fpk", "UITextures.fpk"]
            .iter()
            .find_map(|archive| {
                let archive = dx9.join(archive);
                let left = picture(&archive, "TopLeftCorner.dds").ok()?;
                let right = picture(&archive, "TopRightCorner.dds").ok()?;
                Some([light_fan(left, false), light_fan(right, true)])
            });
        if let Err(problem) = &backdrop {
            crate::log_detail(&format!("Game art: no menu painting ({problem})."));
        }
        if fans.is_none() {
            crate::log_detail("Game art: no corner fans in the game's interface archives.");
        }
        // The ring and the disc are measured once, at their own size (`deco`, the emblem): one
        // of another size is not the game's.
        let sized = |name: &str, side: usize| {
            let found = LAYERS
                .iter()
                .find_map(|archive| picture(&dx9.join(archive), name).ok())
                .filter(|picture| picture.size == [side, side]);
            if found.is_none() {
                crate::log_detail(&format!(
                    "Game art: no {side} px {name} in the game's interface archives."
                ));
            }
            found
        };
        // The three ideology icons, Brave New World's, which share their disc.
        let ideology = |name: &str| {
            LAYERS
                .iter()
                .find_map(|archive| picture(&dx9.join(archive), name).ok())
        };
        let torch = ideology("ideology_freedom_80.dds")
            .zip(ideology("ideology_order_80.dds"))
            .zip(ideology("ideology_autocracy_80.dds"))
            .and_then(|((freedom, order), autocracy)| torch(&freedom, &order, &autocracy));
        if torch.is_none() {
            crate::log_detail("Game art: no torch in the game's ideology icons.");
        }
        Self {
            backdrop: backdrop.ok(),
            fans,
            torch,
            icon_frame: sized("IconFrame64.dds", 64),
            bare_disc: sized("45x45BaseFrame.dds", 45),
            round_check: LAYERS
                .iter()
                .find_map(|archive| round_check(&dx9.join(archive))),
            wonder: wonder(&dx9, &RELEASE_WONDER),
        }
    }
}

/// `painting` from the first of the game's archives that has it, cut for the main button.
fn wonder(dx9: &Path, painting: &WonderPainting) -> Option<egui::ColorImage> {
    let found = WONDER_ARCHIVES
        .iter()
        .find_map(|archive| picture(&dx9.join(archive), painting.texture).ok())
        .and_then(|picture| square(&picture, painting.focus));
    if found.is_none() {
        crate::log_detail(&format!(
            "Game art: no {} in the game's interface archives.",
            painting.texture
        ));
    }
    found
}

/// The square of `image` as tall as it is, its middle `focus` of the way across - or as near
/// to that as keeps it inside the picture. Nothing of a picture taller than it is wide.
fn square(image: &egui::ColorImage, focus: f32) -> Option<egui::ColorImage> {
    let [width, side] = image.size;
    if side == 0 || width < side {
        return None;
    }
    let middle = (focus.clamp(0.0, 1.0) * width as f32).round() as usize;
    let left = middle.saturating_sub(side / 2).min(width - side);
    let pixels = (0..side)
        .flat_map(|row| {
            let from = row * width + left;
            image.pixels[from..from + side].iter().copied()
        })
        .collect();
    Some(egui::ColorImage::new([side, side], pixels))
}

/// The Freedom icon's torch without the disc it lies on, as the Civilopedia traces it for its
/// Forum button (`tools/link_buttons.py`): a white picture, opaque where the torch is and lighter
/// on the faces the light falls on, cut to the torch's own box. The three ideology icons share
/// their disc, so where Order's and Autocracy's agree, that is the bare disc; under their hammer
/// and sword it is filled in from around them. The torch is lighter than the disc in some
/// channel everywhere, its shadow nowhere; of what stands out, only the largest shape is the
/// torch. `None` when the icons differ in size, or show nothing like one.
fn torch(
    freedom: &egui::ColorImage,
    order: &egui::ColorImage,
    autocracy: &egui::ColorImage,
) -> Option<egui::ColorImage> {
    let [side, height] = freedom.size;
    if side != height || side < 16 || order.size != freedom.size || autocracy.size != freedom.size
    {
        return None;
    }
    let count = side * side;
    let rgb = |colour: egui::Color32| {
        [
            f32::from(colour.r()),
            f32::from(colour.g()),
            f32::from(colour.b()),
        ]
    };
    let around = |i: usize| {
        let (y, x) = (i / side, i % side);
        [
            (x > 0).then(|| i - 1),
            (x + 1 < side).then(|| i + 1),
            (y > 0).then(|| i - side),
            (y + 1 < side).then(|| i + side),
        ]
        .into_iter()
        .flatten()
    };
    let mut disc: Vec<Option<[f32; 3]>> = (0..count)
        .map(|i| {
            let (one, two) = (rgb(order.pixels[i]), rgb(autocracy.pixels[i]));
            let apart = (0..3).map(|c| (one[c] - two[c]).abs()).fold(0.0, f32::max);
            (apart <= 24.0).then(|| [0, 1, 2].map(|c| f32::midpoint(one[c], two[c])))
        })
        .collect();
    while disc.iter().any(Option::is_none) {
        let mut filled = disc.clone();
        let mut progress = false;
        for i in (0..count).filter(|i| disc[*i].is_none()) {
            let known: Vec<[f32; 3]> = around(i).filter_map(|j| disc[j]).collect();
            if !known.is_empty() {
                let n = known.len() as f32;
                filled[i] = Some([0, 1, 2].map(|c| known.iter().map(|k| k[c]).sum::<f32>() / n));
                progress = true;
            }
        }
        if !progress {
            return None;
        }
        disc = filled;
    }
    let contrast: Vec<f32> = (0..count)
        .map(|i| {
            let (own, bare) = (rgb(freedom.pixels[i]), disc[i].unwrap_or_default());
            let above = (0..3).map(|c| own[c] - bare[c]).fold(f32::MIN, f32::max);
            (2.0 * above).clamp(0.0, 255.0)
        })
        .collect();
    // The largest connected shape that stands out: the torch, without the disc's stray glints.
    const FLOOR: f32 = 40.0;
    let mut seen = vec![false; count];
    let mut best: Vec<usize> = Vec::new();
    for start in 0..count {
        if seen[start] || contrast[start] < FLOOR {
            continue;
        }
        seen[start] = true;
        let (mut shape, mut stack) = (vec![start], vec![start]);
        while let Some(i) = stack.pop() {
            for j in around(i) {
                if !seen[j] && contrast[j] >= FLOOR {
                    seen[j] = true;
                    shape.push(j);
                    stack.push(j);
                }
            }
        }
        if shape.len() > best.len() {
            best = shape;
        }
    }
    if best.len() < side {
        return None;
    }
    // With its faint edge, so the outline is its true one.
    let mut near = vec![false; count];
    for &i in &best {
        let (y, x) = (i / side, i % side);
        for (ny, nx) in (y.saturating_sub(1)..=(y + 1).min(side - 1))
            .flat_map(|ny| (x.saturating_sub(1)..=(x + 1).min(side - 1)).map(move |nx| (ny, nx)))
        {
            near[ny * side + nx] = true;
        }
    }
    let (xs, ys) = (
        best.iter().map(|i| i % side),
        best.iter().map(|i| i / side),
    );
    let (left, right) = (xs.clone().min()?.saturating_sub(1), (xs.max()? + 2).min(side));
    let (top, bottom) = (ys.clone().min()?.saturating_sub(1), (ys.max()? + 2).min(side));
    let pixels = (top..bottom)
        .flat_map(|y| (left..right).map(move |x| y * side + x))
        .map(|i| {
            if !near[i] {
                return egui::Color32::TRANSPARENT;
            }
            // Opaque from three tenths of the way up, the Civilopedia's silhouette level; the
            // lit faces, where the icon itself is light, in the full tone and the rest shaded.
            let alpha = ((contrast[i] / 255.0 - 0.2) / 0.2).clamp(0.0, 1.0);
            let [r, g, b] = rgb(freedom.pixels[i]);
            let light = (0.3 * r + 0.59 * g + 0.11 * b) / 255.0;
            let tone = 0.72 + 0.28 * ((light - 0.5) / 0.25).clamp(0.0, 1.0);
            let grey = (255.0 * tone).round() as u8;
            egui::Color32::from_rgba_unmultiplied(grey, grey, grey, (255.0 * alpha).round() as u8)
        })
        .collect();
    Some(egui::ColorImage::new([right - left, bottom - top], pixels))
}

/// The round check from one archive, as the Civilopedia cuts it (`civ5_theme_art.py`): each
/// state at rest from the game's 64 px copy, the others from the rows of its 32 px sheet -
/// normal, highlighted, pressed, disabled - every one cut to its circle.
fn round_check(archive: &Path) -> Option<[egui::ColorImage; 8]> {
    let mut states = Vec::with_capacity(8);
    for (large, sheet) in [
        ("IconFrame64CheckOff.dds", "IconFrame32CheckOff.dds"),
        ("IconFrame64Check.dds", "IconFrame32Check.dds"),
    ] {
        let large = picture(archive, large).ok()?;
        let sheet = picture(archive, sheet).ok()?;
        if large.size != [64, 64] || sheet.size != [32, 128] {
            return None;
        }
        states.push(circle(&large, [0, 0, 64, 64])?);
        for row in 1..4 {
            states.push(circle(&sheet, [0, row * 32, 32, 32])?);
        }
    }
    states.try_into().ok()
}

/// The part of `image` inside `[x, y, width, height]` that is not clear, which must be round:
/// a square.
fn circle(image: &egui::ColorImage, [x, y, width, height]: [usize; 4]) -> Option<egui::ColorImage> {
    let at = |px: usize, py: usize| image.pixels[py * image.size[0] + px];
    let seen: Vec<(usize, usize)> = (y..y + height)
        .flat_map(|py| (x..x + width).map(move |px| (px, py)))
        .filter(|&(px, py)| at(px, py).a() > 0)
        .collect();
    let left = seen.iter().map(|p| p.0).min()?;
    let right = seen.iter().map(|p| p.0).max()? + 1;
    let top = seen.iter().map(|p| p.1).min()?;
    let bottom = seen.iter().map(|p| p.1).max()? + 1;
    if right - left != bottom - top {
        return None;
    }
    let pixels = (top..bottom)
        .flat_map(|py| (left..right).map(move |px| (px, py)))
        .map(|(px, py)| at(px, py))
        .collect();
    Some(egui::ColorImage::new([right - left, bottom - top], pixels))
}

/// One interface texture, decoded, with its index if it has one.
fn picture(archive: &Path, name: &str) -> Result<egui::ColorImage, String> {
    let index_name = format!("{}-index.dds", name.trim_end_matches(".dds"));
    let mut archive = Archive::open(archive)?;
    let texture = archive.read(name)?;
    let index = archive.read(&index_name).ok();
    decode(&texture, index.as_deref())
}

// ── FPK ──────────────────────────────────────────────────────────────────────

struct Archive {
    file: BufReader<File>,
    /// Each member's case-folded name, offset and size.
    members: Vec<(String, u64, u64)>,
}

/// More members than any of the game's archives has; past it the index is not one.
const MAX_MEMBERS: u32 = 100_000;
/// The largest member read: the biggest interface texture is ~9 MB.
const MAX_MEMBER: u64 = 64 << 20;

impl Archive {
    fn open(path: &Path) -> Result<Self, String> {
        let file = File::open(path).map_err(|err| format!("{}: {err}", path.display()))?;
        let length = file.metadata().map_err(|err| err.to_string())?.len();
        let mut file = BufReader::new(file);
        let mut magic = [0; 10];
        file.read_exact(&mut magic).map_err(|err| err.to_string())?;
        if &magic != b"\x06\x00\x00\x00FPK_\x00\x00" {
            return Err(format!("{} is not an FPK v6 archive", path.display()));
        }
        let count = read_u32(&mut file)?;
        if count > MAX_MEMBERS {
            return Err("implausible member count".to_owned());
        }
        let mut members = Vec::with_capacity(count as usize);
        for _ in 0..count {
            let name_length = read_u32(&mut file)? as usize;
            if !(1..4096).contains(&name_length) {
                return Err("implausible member name".to_owned());
            }
            let mut name = vec![0; name_length.div_ceil(4) * 4];
            file.read_exact(&mut name).map_err(|err| err.to_string())?;
            name.truncate(name_length);
            while name.last() == Some(&0) {
                name.pop();
            }
            let name = String::from_utf8_lossy(&name).to_lowercase();
            let _ = (read_u32(&mut file)?, read_u32(&mut file)?);
            let size = u64::from(read_u32(&mut file)?);
            let offset = u64::from(read_u32(&mut file)?);
            if offset + size > length {
                return Err("member runs past the archive".to_owned());
            }
            members.push((name, offset, size));
        }
        Ok(Self { file, members })
    }

    fn read(&mut self, name: &str) -> Result<Vec<u8>, String> {
        let wanted = name.to_lowercase();
        let &(_, offset, size) = self
            .members
            .iter()
            .find(|(member, _, _)| *member == wanted)
            .ok_or_else(|| format!("{name} is not in the archive"))?;
        if size > MAX_MEMBER {
            return Err(format!("{name} is implausibly large"));
        }
        self.file
            .seek(SeekFrom::Start(offset))
            .map_err(|err| err.to_string())?;
        let mut data = vec![0; size as usize];
        self.file
            .read_exact(&mut data)
            .map_err(|err| err.to_string())?;
        Ok(data)
    }
}

fn read_u32(reader: &mut impl Read) -> Result<u32, String> {
    let mut bytes = [0; 4];
    reader
        .read_exact(&mut bytes)
        .map_err(|err| err.to_string())?;
    Ok(u32::from_le_bytes(bytes))
}

// ── Block-indexed DDS ────────────────────────────────────────────────────────

fn u32_at(data: &[u8], at: usize) -> Result<u32, String> {
    data.get(at..at + 4)
        .map(|bytes| u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
        .ok_or_else(|| "truncated DDS header".to_owned())
}

/// A DDS header's width and height.
fn dimensions(data: &[u8]) -> Result<(usize, usize), String> {
    if data.len() < 128 || &data[..4] != b"DDS " || u32_at(data, 4)? != 124 {
        return Err("not a DDS texture".to_owned());
    }
    let (height, width) = (u32_at(data, 12)? as usize, u32_at(data, 16)? as usize);
    if width == 0 || height == 0 || width * height > 1 << 26 {
        return Err("implausible DDS dimensions".to_owned());
    }
    Ok((width, height))
}

/// The pixel rows of a DDS, `bytes` per pixel, with any declared pitch dropped. The game's
/// index textures have odd row lengths and declare no pitch: they are not DWORD-aligned.
fn rows(data: &[u8], width: usize, height: usize, bytes: usize) -> Result<Vec<u8>, String> {
    let row = width * bytes;
    let declared = u32_at(data, 20)? as usize;
    let pitch = if u32_at(data, 8)? & 8 != 0 {
        declared
    } else {
        row
    };
    if pitch < row || data.len() - 128 < pitch * height {
        return Err("truncated DDS rows".to_owned());
    }
    Ok((0..height)
        .flat_map(|y| &data[128 + y * pitch..128 + y * pitch + row])
        .copied()
        .collect())
}

/// A plain DXT1 or DXT5 texture's first image, as the wonders' paintings are stored: 4 x 4
/// pixel blocks, each two 16-bit colours and sixteen 2-bit picks between them and two colours
/// mixed from them; a DXT5 block has eight bytes of alpha in front. A painting is opaque, so
/// the alpha is not read and every pixel is.
fn decode_compressed(texture: &[u8], width: usize, height: usize) -> Result<egui::ColorImage, String> {
    let alpha_bytes = if &texture[84..88] == b"DXT5" { 8 } else { 0 };
    let (across, down) = (width.div_ceil(4), height.div_ceil(4));
    let blocks = texture
        .get(128..128 + across * down * (alpha_bytes + 8))
        .ok_or_else(|| "a compressed texture cut short".to_owned())?;
    // A 5-6-5 colour as 8-bit red, green and blue.
    let colour = |packed: u16| {
        let (red, green, blue) = (packed >> 11, (packed >> 5) & 0x3F, packed & 0x1F);
        [
            ((red << 3) | (red >> 2)) as u8,
            ((green << 2) | (green >> 4)) as u8,
            ((blue << 3) | (blue >> 2)) as u8,
        ]
    };
    let mix = |a: [u8; 3], b: [u8; 3], of_a: u16, parts: u16| {
        [0, 1, 2].map(|k| ((u16::from(a[k]) * of_a + u16::from(b[k]) * (parts - of_a)) / parts) as u8)
    };
    let mut pixels = vec![egui::Color32::BLACK; width * height];
    for (number, block) in blocks.chunks_exact(alpha_bytes + 8).enumerate() {
        let block = &block[alpha_bytes..];
        let (first, second) = (
            u16::from_le_bytes([block[0], block[1]]),
            u16::from_le_bytes([block[2], block[3]]),
        );
        let (a, b) = (colour(first), colour(second));
        // DXT1 with the first colour not the larger has one mixed colour and a clear black.
        let palette = if alpha_bytes > 0 || first > second {
            [a, b, mix(a, b, 2, 3), mix(a, b, 1, 3)]
        } else {
            [a, b, mix(a, b, 1, 2), [0, 0, 0]]
        };
        let picks = u32::from_le_bytes([block[4], block[5], block[6], block[7]]);
        let (left, top) = (number % across * 4, number / across * 4);
        for spot in 0..16 {
            let (x, y) = (left + spot % 4, top + spot / 4);
            if x < width && y < height {
                let [red, green, blue] = palette[(picks >> (2 * spot)) as usize & 3];
                pixels[y * width + x] = egui::Color32::from_rgb(red, green, blue);
            }
        }
    }
    Ok(egui::ColorImage::new([width, height], pixels))
}

/// An interface texture put back together: each square block of `texture` placed where
/// `index` says, or, for a plain texture with no index, its pixels as they are. Only the 32-bit
/// BGRA kind the art here uses is read.
fn decode(texture: &[u8], index: Option<&[u8]>) -> Result<egui::ColorImage, String> {
    let (width, height) = dimensions(texture)?;
    if index.is_none() && matches!(&texture[84..88], b"DXT1" | b"DXT5") {
        return decode_compressed(texture, width, height);
    }
    let format = [88, 92, 96, 100, 104].map(|at| u32_at(texture, at));
    if u32_at(texture, 84)? != 0
        || format.iter().any(Result::is_err)
        || format.map(Result::unwrap_or_default) != [32, 0xFF_0000, 0xFF00, 0xFF, 0xFF00_0000]
    {
        return Err("not a 32-bit BGRA texture".to_owned());
    }
    let pixels = rows(texture, width, height, 4)?;
    let marker = &texture[116..121];
    let Some(index) = index else {
        if &marker[..2] == b"BC" {
            return Err("a block-indexed texture without its index".to_owned());
        }
        let rgba: Vec<u8> = pixels
            .chunks_exact(4)
            .flat_map(|bgra| [bgra[2], bgra[1], bgra[0], bgra[3]])
            .collect();
        return Ok(egui::ColorImage::from_rgba_unmultiplied(
            [width, height],
            &rgba,
        ));
    };
    if &marker[..2] != b"BC" {
        return Err("not a block-indexed interface texture".to_owned());
    }
    let block = std::str::from_utf8(&marker[2..])
        .ok()
        .and_then(|digits| usize::from_str_radix(digits, 16).ok())
        .filter(|block| block.is_power_of_two() && *block <= 512)
        .ok_or_else(|| "unreadable block size".to_owned())?;
    if width % block != 0 || height % block != 0 {
        return Err("texture is not whole blocks".to_owned());
    }

    let (index_width, index_height) = dimensions(index)?;
    let index_bytes = match u32_at(index, 88)? {
        8 => 1,
        16 => 2,
        _ => return Err("unreadable index depth".to_owned()),
    };
    let indices: Vec<usize> = rows(index, index_width, index_height, index_bytes)?
        .chunks_exact(index_bytes)
        .map(|entry| {
            if index_bytes == 1 {
                usize::from(entry[0])
            } else {
                usize::from(u16::from_le_bytes([entry[0], entry[1]]))
            }
        })
        .collect();
    let per_row = width / block;
    if indices.iter().any(|&n| n >= per_row * (height / block)) {
        return Err("index points past the texture".to_owned());
    }

    let (out_width, out_height) = (index_width * block, index_height * block);
    if out_width * out_height > 1 << 26 {
        return Err("implausible picture size".to_owned());
    }
    let mut rgba = Vec::with_capacity(out_width * out_height * 4);
    for y in 0..out_height {
        let (block_y, within) = (y / block, y % block);
        for x in 0..index_width {
            let n = indices[block_y * index_width + x];
            let start = ((n / per_row * block + within) * width + n % per_row * block) * 4;
            for bgra in pixels[start..start + block * 4].chunks_exact(4) {
                rgba.extend_from_slice(&[bgra[2], bgra[1], bgra[0], bgra[3]]);
            }
        }
    }
    Ok(egui::ColorImage::from_rgba_unmultiplied(
        [out_width, out_height],
        &rgba,
    ))
}

// ── Lighting the fans ────────────────────────────────────────────────────────

/// A fan lit as the rim it lies under (the Civilopedia's `light_fan`): each row brightened
/// or darkened by a factor that passes, as the rim does, from the rim's top tone to its side
/// tone over the first [`crate::deco::RIM_PASS`] points, so the fan's gold just inside the
/// rim meets it at the rim's own brightness.
fn light_fan(mut fan: egui::ColorImage, mirrored: bool) -> egui::ColorImage {
    let [width, height] = fan.size;
    let scale = width as f32 / crate::deco::FAN;
    let depth = (crate::deco::RIM * scale).round() as usize;
    if depth >= width.min(height) {
        return fan;
    }
    let at = |fan: &egui::ColorImage, x: usize, y: usize| {
        let x = if mirrored { width - 1 - x } else { x };
        fan.pixels[y * width + x].to_srgba_unmultiplied()
    };
    let mean = |colours: Vec<[u8; 4]>| {
        let opaque: Vec<[u8; 4]> = colours.into_iter().filter(|c| c[3] > 200).collect();
        let count = opaque.len().max(1) as f32;
        luminance([0, 1, 2].map(|k| opaque.iter().map(|c| f32::from(c[k])).sum::<f32>() / count))
    };
    let top = mean((0..width).map(|x| at(&fan, x, depth)).collect());
    let side = mean((0..height).map(|y| at(&fan, depth, y)).collect());
    if top <= 0.0 || side <= 0.0 {
        return fan;
    }
    let tone = |c: egui::Color32| luminance([c.r(), c.g(), c.b()].map(f32::from));
    let (top_factor, side_factor) = (
        tone(crate::theme::RIM_TOP) / top,
        tone(crate::theme::RIM_SIDE) / side,
    );
    let passing = crate::deco::RIM_PASS * scale;
    for y in 0..height {
        let factor = top_factor + (side_factor - top_factor) * (y as f32 / passing).min(1.0);
        for pixel in &mut fan.pixels[y * width..(y + 1) * width] {
            let [r, g, b, a] = pixel.to_srgba_unmultiplied();
            let lit = |c: u8| (f32::from(c) * factor).round().min(255.0) as u8;
            *pixel = egui::Color32::from_rgba_unmultiplied(lit(r), lit(g), lit(b), a);
        }
    }
    fan
}

fn luminance([r, g, b]: [f32; 3]) -> f32 {
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

#[cfg(test)]
#[allow(clippy::unreachable)]
mod tests {
    use super::*;

    /// A DDS header with the fields the decoder reads.
    fn dds(width: u32, height: u32, bits: u32, masks: [u32; 4], marker: &[u8]) -> Vec<u8> {
        let mut header = vec![0; 128];
        header[..4].copy_from_slice(b"DDS ");
        header[4..8].copy_from_slice(&124u32.to_le_bytes());
        header[12..16].copy_from_slice(&height.to_le_bytes());
        header[16..20].copy_from_slice(&width.to_le_bytes());
        header[32..45].copy_from_slice(b"FTXTInterface");
        header[76..80].copy_from_slice(&32u32.to_le_bytes());
        header[88..92].copy_from_slice(&bits.to_le_bytes());
        for (k, mask) in masks.iter().enumerate() {
            header[92 + 4 * k..96 + 4 * k].copy_from_slice(&mask.to_le_bytes());
        }
        header[116..116 + marker.len()].copy_from_slice(marker);
        header
    }

    /// Two 2x2 blocks packed side by side, red then blue, and an index that lays them out
    /// blue over red: the picture comes back in the index's order, not the packing's.
    #[test]
    fn blocks_are_laid_out_where_the_index_says() {
        let mut texture = dds(4, 2, 32, [0xFF_0000, 0xFF00, 0xFF, 0xFF00_0000], b"BC002");
        // BGRA rows: each row is two red pixels then two blue ones.
        for _ in 0..2 {
            texture.extend([0, 0, 255, 255, 0, 0, 255, 255]);
            texture.extend([255, 0, 0, 255, 255, 0, 0, 255]);
        }
        let mut index = dds(1, 2, 16, [0; 4], b"BC002");
        index.extend(1u16.to_le_bytes());
        index.extend(0u16.to_le_bytes());

        let Ok(picture) = decode(&texture, Some(&index)) else {
            unreachable!("a well-formed texture decodes")
        };
        assert_eq!(picture.size, [2, 4]);
        assert_eq!(picture.pixels[0], egui::Color32::BLUE);
        assert_eq!(picture.pixels[3], egui::Color32::BLUE);
        assert_eq!(picture.pixels[4], egui::Color32::RED);
        assert_eq!(picture.pixels[7], egui::Color32::RED);
    }

    #[test]
    fn an_index_past_the_texture_is_refused() {
        let mut texture = dds(2, 2, 32, [0xFF_0000, 0xFF00, 0xFF, 0xFF00_0000], b"BC002");
        texture.extend([0; 16]);
        let mut index = dds(1, 1, 16, [0; 4], b"BC002");
        index.extend(1u16.to_le_bytes());
        assert!(decode(&texture, Some(&index)).is_err());
    }

    /// A plain texture, as `45x45BaseFrame` is, comes back pixel for pixel; a block-indexed one
    /// without its index is refused rather than read scrambled.
    #[test]
    fn a_texture_without_an_index_is_read_as_it_is() {
        let mut plain = dds(2, 1, 32, [0xFF_0000, 0xFF00, 0xFF, 0xFF00_0000], b"COLOR");
        plain.extend([0, 0, 255, 255, 255, 0, 0, 255]);
        let Ok(picture) = decode(&plain, None) else {
            unreachable!("a plain texture decodes")
        };
        assert_eq!(picture.size, [2, 1]);
        assert_eq!(picture.pixels, [egui::Color32::RED, egui::Color32::BLUE]);

        let mut packed = dds(2, 2, 32, [0xFF_0000, 0xFF00, 0xFF, 0xFF00_0000], b"BC002");
        packed.extend([0; 16]);
        assert!(decode(&packed, None).is_err());
    }

    /// An archive with two members is read back by name, whatever the case.
    #[test]
    fn members_are_found_by_name() {
        let directory = tempfile::tempdir().unwrap_or_else(|err| unreachable!("{err}"));
        let path = directory.path().join("art.fpk");
        let mut bytes = b"\x06\x00\x00\x00FPK_\x00\x00".to_vec();
        bytes.extend(2u32.to_le_bytes());
        let header_end = 10 + 4 + 2 * (4 + 8 + 16);
        for (k, name) in [b"One.dds".as_slice(), b"Two.dds".as_slice()]
            .iter()
            .enumerate()
        {
            bytes.extend((name.len() as u32).to_le_bytes());
            bytes.extend(*name);
            bytes.push(0);
            bytes.extend([0; 8]);
            bytes.extend(3u32.to_le_bytes());
            bytes.extend((header_end as u32 + 3 * k as u32).to_le_bytes());
        }
        bytes.extend(b"abcxyz");
        std::fs::write(&path, bytes).unwrap_or_else(|err| unreachable!("{err}"));

        let Ok(mut archive) = Archive::open(&path) else {
            unreachable!("the archive opens")
        };
        assert_eq!(
            archive.read("two.DDS").ok().as_deref(),
            Some(b"xyz".as_slice())
        );
        assert_eq!(
            archive.read("one.dds").ok().as_deref(),
            Some(b"abc".as_slice())
        );
        assert!(archive.read("three.dds").is_err());
    }

    /// No game, no art, and no panic.
    #[test]
    fn a_folder_without_the_game_gives_no_art() {
        let art = GameArt::read(Path::new("/nowhere/at/all"));
        assert!(art.wonder.is_none());
        assert!(art.backdrop.is_none());
        assert!(art.fans.is_none());
        assert!(art.icon_frame.is_none());
        assert!(art.bare_disc.is_none());
    }

    /// The cut for the main button's face: as tall as the painting, about its focus, and
    /// never off its edge.
    #[test]
    fn a_painting_is_cut_to_a_square_about_its_focus() {
        let wide = egui::ColorImage::new(
            [6, 2],
            (0..12u8).map(|k| egui::Color32::from_gray(k % 6)).collect(),
        );
        let greys = |focus: f32| -> Option<Vec<u8>> {
            square(&wide, focus).map(|cut| cut.pixels.iter().map(|p| p.r()).collect())
        };
        assert_eq!(greys(0.5), Some(vec![2, 3, 2, 3]));
        assert_eq!(greys(0.0), Some(vec![0, 1, 0, 1]));
        assert_eq!(greys(1.0), Some(vec![4, 5, 4, 5]));
        assert!(square(&egui::ColorImage::new([1, 2], vec![egui::Color32::WHITE; 2]), 0.5).is_none());
    }

    /// A DXT1 texture is read block by block: here one block, its top row the first colour,
    /// the next the second, then the two mixes.
    #[test]
    fn a_dxt1_painting_is_decoded() {
        let mut texture = vec![0u8; 128];
        texture[..4].copy_from_slice(b"DDS ");
        texture[4..8].copy_from_slice(&124u32.to_le_bytes());
        texture[12..16].copy_from_slice(&4u32.to_le_bytes());
        texture[16..20].copy_from_slice(&4u32.to_le_bytes());
        texture[84..88].copy_from_slice(b"DXT1");
        // Pure red, then pure blue; rows of picks 0, 1, 2, 3.
        texture.extend_from_slice(&0xF800u16.to_le_bytes());
        texture.extend_from_slice(&0x001Fu16.to_le_bytes());
        texture.extend_from_slice(&[0b0000_0000, 0b0101_0101, 0b1010_1010, 0b1111_1111]);
        let Ok(picture) = decode(&texture, None) else {
            unreachable!("a whole DXT1 block decodes");
        };
        assert_eq!(picture.size, [4, 4]);
        let row = |y: usize| picture.pixels[y * 4].to_array();
        assert_eq!(row(0), [255, 0, 0, 255]);
        assert_eq!(row(1), [0, 0, 255, 255]);
        assert_eq!(row(2), [170, 0, 85, 255]);
        assert_eq!(row(3), [85, 0, 170, 255]);
        texture.truncate(130);
        assert!(decode(&texture, None).is_err());
    }
}
