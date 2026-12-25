// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! The shapes at the end of a packed object record: words read one after the
//! other, turned into faces here. `docs/WEB.md` documents the layout.

use crate::{
    errors::CodedError,
    textures::WebTextures,
    world::{OBJECT_FRAME_BYTES, Words, decode_frame, malformed, too_many},
};
use tilewright_render_world::{
    BlockShape, Cap, EaveShape, Error, Frame, MAXIMUM_MOUND_STEPS, MAXIMUM_OBJECT_FACES,
    MAXIMUM_PANES, MAXIMUM_ROCK_GROUNDS, Material, MoundShape, ObjectFace, Opening, Pane,
    Projection, RockKind, RockShape, RockTile, Shape, ShapeArt, ShapePlace, Side, WallShape,
    WallSide, shape_faces,
};

/// Builds the faces of `count` shapes on `tile` and returns what follows them.
///
/// # Errors
/// Returns `invalid-world` for a malformed or invalid shape, `unknown-texture`,
/// or `limit-exceeded` for more faces than an object may have.
pub fn decode_shapes<'a>(
    records: &'a [u8],
    count: usize,
    tile: [i64; 2],
    textures: &WebTextures,
) -> Result<(Vec<ObjectFace>, &'a [u8]), CodedError> {
    if count == 0 {
        return Ok((Vec::new(), records));
    }
    // Every shape has a face.
    if count > MAXIMUM_OBJECT_FACES {
        return Err(too_many("an object lists too many shapes"));
    }
    let mut reader = Reader { records, textures };
    let size = reader.word()?;
    let [tile_width, tile_height] = [size & 0xffff, size >> 16];
    let projection = if tile_height == 0 {
        Projection::TopDown {
            tile_size: tile_width,
        }
    } else {
        Projection::Isometric {
            tile_width,
            tile_height,
        }
    };
    let shapes = (0..count)
        .map(|_| reader.shape())
        .collect::<Result<Vec<_>, _>>()?;
    let faces =
        shape_faces(&ShapePlace { tile, projection }, &shapes).map_err(|error| match error {
            Error::Scene(_) => too_many("an object's shapes need too many faces"),
            Error::InvalidValue => malformed("a shape holds a value out of range"),
        })?;
    Ok((faces, reader.records))
}

struct Reader<'a, 't> {
    records: &'a [u8],
    textures: &'t WebTextures,
}

impl Reader<'_, '_> {
    fn take(&mut self, bytes: usize) -> Result<&[u8], CodedError> {
        let (taken, rest) = self
            .records
            .split_at_checked(bytes)
            .ok_or_else(|| malformed("buffer ends inside a shape"))?;
        self.records = rest;
        Ok(taken)
    }

    fn word(&mut self) -> Result<u32, CodedError> {
        self.take(4).map(|word| Words(word).word(0))
    }

    fn flag(&mut self) -> Result<bool, CodedError> {
        match self.word()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(malformed("a shape holds unknown values")),
        }
    }

    fn floats<const N: usize>(&mut self) -> Result<[f32; N], CodedError> {
        self.take(N * 4).map(|words| Words(words).floats(0))
    }

    fn list(&mut self, length: usize) -> Result<Vec<f32>, CodedError> {
        let words = Words(self.take(length * 4)?);
        Ok((0..length).map(|index| words.float(index)).collect())
    }

    fn art(&mut self) -> Result<ShapeArt, CodedError> {
        let textures = self.textures;
        let frame = decode_frame(&Words(self.take(OBJECT_FRAME_BYTES)?), textures)?;
        if frame.millis != 0 {
            return Err(malformed("a shape holds unknown values"));
        }
        Ok(ShapeArt {
            texture: frame.texture,
            rect: frame.rect,
        })
    }

    fn material(&mut self) -> Result<Material, CodedError> {
        let [across, down, rise] = self.floats()?;
        Ok(Material {
            tiles: [across, down],
            rise,
            dye: self.floats()?,
            brightness: self.floats()?,
            limit: self.floats::<1>()?[0],
            turn: self.flag()?,
            south: self.art()?,
            east: self.art()?,
            top: self.art()?,
        })
    }

    fn optional_material(&mut self, there: bool) -> Result<Option<Material>, CodedError> {
        there.then(|| self.material()).transpose()
    }

    fn cap(&mut self) -> Result<Option<Cap>, CodedError> {
        if !self.flag()? {
            return Ok(None);
        }
        let [height, over, shade, reach] = self.floats()?;
        Ok(Some(Cap {
            height,
            over,
            shade,
            reach,
            ends: [self.flag()?, self.flag()?],
            material: self.material()?,
        }))
    }

    fn shape(&mut self) -> Result<Shape, CodedError> {
        match self.word()? {
            1 => self.wall().map(Shape::Wall),
            2 => self.block().map(Shape::Block),
            3 => self.eave().map(Shape::Eave),
            4 => self.mound().map(Shape::Mound),
            5 => self.rock().map(|rock| Shape::Rock(Box::new(rock))),
            _ => Err(malformed("unknown shape")),
        }
    }

    fn wall(&mut self) -> Result<WallShape, CodedError> {
        let [height, base, thickness, soften] = self.floats()?;
        let coped = self.flag()?;
        let cap = self.cap()?;
        let sides = [self.word()?, self.word()?];
        let material = self.material()?;
        let coping = self.optional_material(coped)?;
        let mut side = |kind| match kind {
            0 => Ok(WallSide::Open),
            1 => Ok(WallSide::Joined),
            2 => Ok(WallSide::Solid),
            3 => self
                .opening()
                .map(|opening| WallSide::Opening(Box::new(opening))),
            _ => Err(malformed("unknown side of a wall")),
        };
        Ok(WallShape {
            south: side(sides[0])?,
            east: side(sides[1])?,
            height,
            base,
            thickness,
            material,
            coping,
            cap,
            soften,
        })
    }

    fn opening(&mut self) -> Result<Opening, CodedError> {
        let [from, to, low, high, arch, depth] = self.floats()?;
        let count = self.word()? as usize;
        let framed = self.flag()?;
        if count > MAXIMUM_PANES {
            return Err(too_many("an opening lists too many panes"));
        }
        let panes = (0..count)
            .map(|_| {
                let [alpha, shade] = self.floats()?;
                Ok(Pane {
                    alpha,
                    shade,
                    inside: self.flag()?,
                    material: self.material()?,
                })
            })
            .collect::<Result<_, CodedError>>()?;
        let frame = if framed {
            let [width] = self.floats()?;
            Some(Frame {
                width,
                bars: self.flag()?,
                material: self.material()?,
            })
        } else {
            None
        };
        Ok(Opening {
            span: [from, to],
            heights: [low, high],
            arch,
            depth,
            panes,
            frame,
        })
    }

    fn block(&mut self) -> Result<BlockShape, CodedError> {
        let heights = self.floats()?;
        let south = self.floats()?;
        let east = self.floats()?;
        let [base] = self.floats()?;
        let shades = self.floats()?;
        let [soften] = self.floats()?;
        let wall_top = self.flag()?;
        let sided = self.flag()?;
        let cap = self.cap()?;
        Ok(BlockShape {
            heights,
            south,
            east,
            base,
            shades,
            soften,
            wall_top,
            cap,
            material: self.material()?,
            sides: self.optional_material(sided)?,
        })
    }

    fn eave(&mut self) -> Result<EaveShape, CodedError> {
        let side = match self.word()? {
            0 => Side::North,
            1 => Side::East,
            2 => Side::South,
            3 => Side::West,
            _ => return Err(malformed("unknown side of an eave")),
        };
        let [height, over, fall, left, right, shade, trim] = self.floats()?;
        let trimmed = self.flag()?;
        Ok(EaveShape {
            side,
            height,
            over,
            fall,
            ends: [left, right],
            shade,
            material: self.material()?,
            trim: self
                .optional_material(trimmed)?
                .map(|material| (material, trim)),
        })
    }

    fn mound(&mut self) -> Result<MoundShape, CodedError> {
        let steps = u8::try_from(self.word()?)
            .ok()
            .filter(|steps| *steps <= MAXIMUM_MOUND_STEPS)
            .ok_or_else(|| too_many("a mound has too many steps"))?;
        let [relief, across, down] = self.floats()?;
        let dimmed = self.flag()?;
        let art = self.art()?;
        let side = usize::from(steps);
        let heights = self.list((side + 3).pow(2))?;
        let shades = self.list(if dimmed { (side + 1).pow(2) } else { 0 })?;
        Ok(MoundShape {
            steps,
            heights,
            shades,
            relief,
            art,
            repeat: [across, down],
        })
    }

    fn rock(&mut self) -> Result<RockShape, CodedError> {
        // The world compiler refuses other grains.
        let grain = u8::try_from(self.word()?).unwrap_or(0);
        let [roughness, base, soften, top_shade] = self.floats()?;
        let repeat = self.floats()?;
        let margin = self.floats()?;
        let dye = self.floats()?;
        let [limit] = self.floats()?;
        let grounds = self.word()?;
        if grounds as usize > MAXIMUM_ROCK_GROUNDS {
            return Err(malformed("a rock has too many pictures of ground"));
        }
        let art = self.art()?;
        let ground = (0..grounds).map(|_| self.art()).collect::<Result<_, _>>()?;
        let mut around = [RockTile::default(); 9];
        for tile in &mut around {
            let what = self.word()?;
            let [floor, top] = self.floats()?;
            *tile = RockTile {
                kind: match what & 0xff {
                    0 => RockKind::Open,
                    1 => RockKind::Rock,
                    2 => RockKind::Block,
                    3 => RockKind::South,
                    4 => RockKind::East,
                    5 => RockKind::Corner,
                    _ => return Err(malformed("unknown tile beside a rock")),
                },
                floor,
                top,
                above: what & 0x100 != 0,
                below: what & 0x200 != 0,
            };
            if what > 0x3ff {
                return Err(malformed("a shape holds unknown values"));
            }
        }
        Ok(RockShape {
            around,
            grain,
            roughness,
            base,
            soften,
            top_shade,
            art,
            repeat,
            margin,
            dye,
            limit,
            ground,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::decode_shapes;
    use crate::{
        textures::WebTextures,
        world::{OBJECT_HEAD_BYTES, decode_objects, encode_object},
    };
    use tilewright_render_world::{
        Anchor, BlockShape, Cap, EaveShape, Frame, MAXIMUM_OBJECT_FACES, Material, MoundShape,
        Opening, Pane, Projection, RockKind, RockShape, RockTile, Shape, ShapeArt, ShapePlace,
        Side, TextureRef, WallShape, WallSide, WorldObject, shape_faces,
    };
    use tilewright_scene::{ResourceId, SceneLimits, SemanticId, TextureRect};

    /// Writes shapes as the TypeScript package does.
    #[derive(Default)]
    struct Writer(Vec<u8>);

    impl Writer {
        fn word(&mut self, value: u32) {
            self.0.extend_from_slice(&value.to_le_bytes());
        }

        fn floats(&mut self, values: &[f32]) {
            for value in values {
                self.word(value.to_bits());
            }
        }

        fn art(&mut self, art: ShapeArt) {
            self.0.extend_from_slice(&art.texture.id.0.to_le_bytes());
            self.0
                .extend_from_slice(&art.texture.revision.to_le_bytes());
            let rect = art
                .rect
                .map_or([0; 4], |rect| [rect.x, rect.y, rect.width, rect.height]);
            for value in rect.into_iter().chain([0]) {
                self.word(value);
            }
            self.0.extend_from_slice(&art.texture.digest.0);
        }

        fn material(&mut self, material: &Material) {
            self.floats(&material.tiles);
            self.floats(&[material.rise]);
            self.floats(&material.dye);
            self.floats(&material.brightness);
            self.floats(&[material.limit]);
            self.word(material.turn.into());
            for art in [material.south, material.east, material.top] {
                self.art(art);
            }
        }

        fn cap(&mut self, cap: Option<&Cap>) {
            self.word(cap.is_some().into());
            if let Some(cap) = cap {
                self.floats(&[cap.height, cap.over, cap.shade, cap.reach]);
                for end in cap.ends {
                    self.word(end.into());
                }
                self.material(&cap.material);
            }
        }

        fn opening(&mut self, opening: &Opening) {
            self.floats(&opening.span);
            self.floats(&opening.heights);
            self.floats(&[opening.arch, opening.depth]);
            self.word(u32::try_from(opening.panes.len()).unwrap());
            self.word(opening.frame.is_some().into());
            for pane in &opening.panes {
                self.floats(&[pane.alpha, pane.shade]);
                self.word(pane.inside.into());
                self.material(&pane.material);
            }
            if let Some(frame) = opening.frame {
                self.floats(&[frame.width]);
                self.word(frame.bars.into());
                self.material(&frame.material);
            }
        }

        fn wall(&mut self, wall: &WallShape) {
            self.word(1);
            self.floats(&[wall.height, wall.base, wall.thickness, wall.soften]);
            self.word(wall.coping.is_some().into());
            self.cap(wall.cap.as_ref());
            for side in [&wall.south, &wall.east] {
                self.word(match side {
                    WallSide::Open => 0,
                    WallSide::Joined => 1,
                    WallSide::Solid => 2,
                    WallSide::Opening(_) => 3,
                });
            }
            self.material(&wall.material);
            if let Some(coping) = &wall.coping {
                self.material(coping);
            }
            for side in [&wall.south, &wall.east] {
                if let WallSide::Opening(opening) = side {
                    self.opening(opening);
                }
            }
        }

        fn shape(&mut self, shape: &Shape) {
            match shape {
                Shape::Wall(wall) => self.wall(wall),
                Shape::Block(block) => {
                    self.word(2);
                    self.floats(&block.heights);
                    self.floats(&block.south);
                    self.floats(&block.east);
                    self.floats(&[block.base]);
                    self.floats(&block.shades);
                    self.floats(&[block.soften]);
                    self.word(block.wall_top.into());
                    self.word(block.sides.is_some().into());
                    self.cap(block.cap.as_ref());
                    self.material(&block.material);
                    if let Some(sides) = &block.sides {
                        self.material(sides);
                    }
                }
                Shape::Eave(eave) => {
                    self.word(3);
                    self.word(match eave.side {
                        Side::North => 0,
                        Side::East => 1,
                        Side::South => 2,
                        Side::West => 3,
                    });
                    self.floats(&[eave.height, eave.over, eave.fall]);
                    self.floats(&eave.ends);
                    self.floats(&[eave.shade, eave.trim.map_or(0.0, |(_, height)| height)]);
                    self.word(eave.trim.is_some().into());
                    self.material(&eave.material);
                    if let Some((trim, _)) = &eave.trim {
                        self.material(trim);
                    }
                }
                Shape::Mound(mound) => {
                    self.word(4);
                    self.word(mound.steps.into());
                    self.floats(&[mound.relief]);
                    self.floats(&mound.repeat);
                    self.word((!mound.shades.is_empty()).into());
                    self.art(mound.art);
                    self.floats(&mound.heights);
                    self.floats(&mound.shades);
                }
                Shape::Rock(rock) => {
                    self.word(5);
                    self.word(rock.grain.into());
                    self.floats(&[rock.roughness, rock.base, rock.soften, rock.top_shade]);
                    self.floats(&rock.repeat);
                    self.floats(&rock.margin);
                    self.floats(&rock.dye);
                    self.floats(&[rock.limit]);
                    self.word(u32::try_from(rock.ground.len()).unwrap());
                    self.art(rock.art);
                    for art in &rock.ground {
                        self.art(*art);
                    }
                    for tile in &rock.around {
                        let flags = u32::from(tile.above) << 8 | u32::from(tile.below) << 9;
                        self.word(flags | tile.kind as u32);
                        self.floats(&[tile.floor, tile.top]);
                    }
                }
            }
        }
    }

    const ISOMETRIC: (u32, Projection) = (
        0x0018_0030, // 48 across, 24 down.
        Projection::Isometric {
            tile_width: 48,
            tile_height: 24,
        },
    );

    fn store() -> (WebTextures, [TextureRef; 3]) {
        let textures = WebTextures::default();
        let art = [1, 2, 3_u8].map(|id| {
            let id = u64::from(id);
            let digest = textures
                .insert(ResourceId(id), 1, 4, 1, &[u8::try_from(id).unwrap(); 16])
                .unwrap();
            TextureRef {
                id: ResourceId(id),
                revision: 1,
                digest,
                width: 4,
                height: 1,
            }
        });
        (textures, art)
    }

    #[allow(clippy::too_many_lines)] // Mostly literals.
    fn shapes(textures: [TextureRef; 3]) -> Vec<Shape> {
        let [south, east, top] = textures.map(|texture| ShapeArt {
            texture,
            rect: None,
        });
        let cut = ShapeArt {
            rect: Some(TextureRect {
                x: 1,
                y: 0,
                width: 2,
                height: 1,
            }),
            ..south
        };
        let material = Material {
            south,
            east,
            top,
            tiles: [2.0, 1.5],
            ..Material::new(south, 21.0)
        };
        let other = Material {
            south: cut,
            east: cut,
            top: cut,
            tiles: [0.5, 1.0],
            rise: 9.0,
            dye: [0.5, 1.0, 1.75],
            brightness: [1.25, 1.5, 0.75],
            limit: 1.625,
            turn: true,
        };
        let hole = Opening {
            span: [0.25, 0.75],
            heights: [5.0, 30.0],
            arch: 7.0,
            depth: 0.125,
            panes: vec![
                Pane {
                    material,
                    alpha: 0.5,
                    shade: 1.5,
                    inside: true,
                },
                Pane {
                    material: other,
                    alpha: 0.25,
                    shade: 1.0,
                    inside: false,
                },
            ],
            frame: Some(Frame {
                material: other,
                width: 2.0,
                bars: true,
            }),
        };
        let plain = Opening {
            panes: Vec::new(),
            frame: None,
            ..hole.clone()
        };
        let cap = Cap {
            material: other,
            height: 4.0,
            over: 0.125,
            ends: [true, false],
            shade: 0.25,
            reach: 6.0,
        };
        let wall = |south, east, coping: Option<Material>| {
            Shape::Wall(WallShape {
                south,
                east,
                height: 40.0,
                base: 3.0,
                thickness: 0.25,
                material,
                coping,
                cap: coping.is_none().then_some(cap),
                soften: 0.5,
            })
        };
        let holed = |opening| WallSide::Opening(Box::new(opening));
        let block = BlockShape {
            heights: [1.0, 2.0, 3.0, 5.0],
            south: [0.5, 0.25],
            east: [0.0, 0.75],
            base: 2.0,
            material,
            sides: Some(other),
            shades: [0.5, 1.0, 1.5, 2.0],
            soften: 0.375,
            wall_top: false,
            cap: None,
        };
        let eave = |side, trim| {
            Shape::Eave(EaveShape {
                side,
                height: 4.0,
                over: 0.25,
                fall: 8.0,
                ends: [0.125, -0.25],
                material,
                trim,
                shade: 0.75,
            })
        };
        let mound = MoundShape {
            steps: 1,
            heights: (0..16_u8).map(f32::from).collect(),
            shades: vec![0.5, 1.0, 1.5, 2.0],
            relief: 1.25,
            art: cut,
            repeat: [17.0, 13.0],
        };
        let mut around = [
            RockKind::Open,
            RockKind::Rock,
            RockKind::Block,
            RockKind::South,
            RockKind::Rock,
            RockKind::East,
            RockKind::Corner,
            RockKind::Open,
            RockKind::Rock,
        ]
        .map(|kind| RockTile {
            kind,
            floor: 2.0,
            top: 31.0,
            ..RockTile::default()
        });
        around[1].above = true;
        around[8].below = true;
        let rock = RockShape {
            around,
            grain: 4,
            roughness: 1.5,
            base: 7.0,
            soften: 0.5,
            top_shade: 0.75,
            art: cut,
            repeat: [19.0, 23.0],
            margin: [5.0, 3.0],
            dye: [1.5, 1.0, 0.5],
            limit: 1.25,
            ground: vec![other.south, cut],
        };
        vec![
            wall(holed(hole), WallSide::Joined, Some(other)),
            wall(WallSide::Solid, holed(plain), None),
            wall(WallSide::Open, WallSide::Open, None),
            Shape::Block(block),
            Shape::Block(BlockShape {
                heights: [9.0; 4],
                sides: None,
                wall_top: true,
                cap: Some(cap),
                ..block
            }),
            eave(Side::North, None),
            eave(Side::East, Some((other, 3.0))),
            eave(Side::South, Some((other, 2.0))),
            eave(Side::West, None),
            Shape::Mound(MoundShape {
                shades: Vec::new(),
                ..mound.clone()
            }),
            Shape::Mound(mound),
            Shape::Rock(Box::new(rock)),
        ]
    }

    #[test]
    fn records_give_the_faces_of_their_shapes() {
        let (textures, art) = store();
        let shapes = shapes(art);
        let tile = [5, -3];
        for (size, projection) in [ISOMETRIC, (32, Projection::TopDown { tile_size: 32 })] {
            let place = ShapePlace { tile, projection };
            for shape in &shapes {
                let one = std::slice::from_ref(shape);
                let mut writer = Writer::default();
                writer.word(size);
                writer.shape(shape);
                writer.word(99);
                let (faces, rest) = decode_shapes(&writer.0, 1, tile, &textures).unwrap();
                assert_eq!(faces, shape_faces(&place, one).unwrap());
                assert_eq!(rest, 99_u32.to_le_bytes());
                // Cut short anywhere, it is refused.
                for length in (0..writer.0.len() - 4).step_by(4) {
                    assert!(decode_shapes(&writer.0[..length], 1, tile, &textures).is_err());
                }
            }
        }
    }

    #[test]
    fn an_object_draws_its_shapes_before_its_faces() {
        let (textures, art) = store();
        let shapes = shapes(art);
        let mut writer = Writer::default();
        writer.word(ISOMETRIC.0);
        for shape in &shapes {
            writer.shape(shape);
        }
        let place = ShapePlace {
            tile: [2, 7],
            projection: ISOMETRIC.1,
        };
        let built = shape_faces(&place, &shapes).unwrap();
        let plain = WorldObject::new(SemanticId(2), [0, 0], 1, Anchor::Standing, art[0]);
        let object = |faces| WorldObject {
            faces,
            ..WorldObject::new(SemanticId(1), place.tile, 1, Anchor::Standing, art[0])
        };
        let pack = |listed: usize| {
            let mut bytes = encode_object(&object(vec![built[0]; listed]));
            let count = u32::try_from(shapes.len()).unwrap();
            bytes[OBJECT_HEAD_BYTES - 4..OBJECT_HEAD_BYTES].copy_from_slice(&count.to_le_bytes());
            bytes.extend_from_slice(&writer.0);
            bytes.extend(encode_object(&plain));
            decode_objects(&bytes, &textures, SceneLimits::default())
        };
        let faces = [built.clone(), vec![built[0]; 2]].concat();
        assert_eq!(pack(2).unwrap(), [object(faces), plain.clone()]);
        let room = MAXIMUM_OBJECT_FACES - built.len();
        assert!(pack(room).is_ok());
        let error = pack(room + 1).unwrap_err().message();
        assert!(error.contains("too many faces"), "{error}");

        // What is wrong with a shape comes with its object's ID.
        writer.0[8..12].copy_from_slice(&f32::NAN.to_le_bytes());
        let mut bytes = encode_object(&object(Vec::new()));
        bytes[OBJECT_HEAD_BYTES - 4..OBJECT_HEAD_BYTES].copy_from_slice(&1_u32.to_le_bytes());
        bytes.extend_from_slice(&writer.0);
        let error = decode_objects(&bytes, &textures, SceneLimits::default()).unwrap_err();
        assert_eq!(
            error.message(),
            "invalid-world: object 1: a shape holds a value out of range"
        );
    }

    /// A small record can build many faces, so one change is bounded as a whole.
    #[test]
    fn a_change_builds_a_bounded_number_of_faces() {
        let (textures, art) = store();
        let art = ShapeArt {
            texture: art[0],
            rect: None,
        };
        // 31 by 31 repeats on its top.
        let block = Shape::Block(BlockShape {
            heights: [0.0; 4],
            south: [0.0; 2],
            east: [0.0; 2],
            base: 0.0,
            material: Material {
                south: art,
                east: art,
                top: art,
                tiles: [1.0 / 31.0; 2],
                rise: 1.0,
                ..Material::new(art, 1.0)
            },
            sides: None,
            shades: [1.0; 4],
            soften: 0.0,
            wall_top: false,
            cap: None,
        });
        let mut writer = Writer::default();
        writer.word(ISOMETRIC.0);
        writer.shape(&block);
        let plain = WorldObject::new(SemanticId(1), [0, 0], 1, Anchor::Standing, art.texture);
        let mut record = encode_object(&plain);
        record[OBJECT_HEAD_BYTES - 4..OBJECT_HEAD_BYTES].copy_from_slice(&1_u32.to_le_bytes());
        record.extend_from_slice(&writer.0);
        let limits = SceneLimits {
            maximum_quads: 240,
            ..SceneLimits::default()
        };
        let decode = |count| decode_objects(&record.repeat(count), &textures, limits);
        let objects = decode(1).unwrap();
        assert_eq!(objects[0].faces.len(), 961);
        assert_eq!(decode(1).unwrap().len(), 1);
        let error = decode(2).unwrap_err().message();
        assert!(error.contains("too many faces from shapes"), "{error}");
    }

    #[test]
    fn malformed_shapes_are_refused() {
        let (textures, art) = store();
        let shapes = shapes(art);
        let refused = |index: usize, word: usize, value: u32| {
            let mut writer = Writer::default();
            writer.word(ISOMETRIC.0);
            writer.shape(&shapes[index]);
            writer.0[word * 4..word * 4 + 4].copy_from_slice(&value.to_le_bytes());
            let error = decode_shapes(&writer.0, 1, [0, 0], &textures).unwrap_err();
            error.message()
        };
        // Words count from the projection's: 1 is the kind.
        for (index, word, value, message) in [
            (0, 0, 0, "out of range"),
            (0, 1, 0, "unknown shape"),
            (0, 1, 6, "unknown shape"),
            (0, 2, f32::NAN.to_bits(), "out of range"),
            (0, 6, 2, "unknown values"),
            (0, 7, 2, "unknown values"),
            (0, 8, 4, "unknown side"),
            (0, 10, 1.0e-20_f32.to_bits(), "too many faces"),
            (0, 13, 3.0_f32.to_bits(), "out of range"),
            (0, 20, 2, "unknown values"),
            (0, 21, 9, "is not uploaded"),
            (0, 29, 1, "unknown values"),
            (0, 10 + 2 * 62 + 6, 5, "too many panes"),
            (2, 12, 2, "unknown values"),
            (3, 15, 3.0_f32.to_bits(), "out of range"),
            (3, 16, 2, "unknown values"),
            (3, 17, 2, "unknown values"),
            (3, 18, 2, "unknown values"),
            (6, 2, 4, "unknown side"),
            (9, 2, 9, "too many steps"),
            (9, 2, 0, "out of range"),
            (11, 2, 3, "out of range"),
            (11, 2, 257, "out of range"),
            (11, 11, 3.0_f32.to_bits(), "out of range"),
            (11, 15, 5, "too many pictures"),
            (11, 67, 6, "unknown tile"),
            (11, 67, 0x400, "unknown values"),
        ] {
            let error = refused(index, word, value);
            assert!(error.contains(message), "{index} {word}: {error}");
        }
        let many = decode_shapes(&[], MAXIMUM_OBJECT_FACES + 1, [0, 0], &textures);
        assert!(many.unwrap_err().message().contains("too many shapes"));
    }
}
