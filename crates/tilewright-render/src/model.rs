// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Makes a model file from a `.glb` and a recipe, `tilewright.model-recipe/1`.
//! `docs/MODELS.md` describes both.

use crate::{
    clips::{Clip, Place, UNMOVED, turned},
    dressed,
    glb::{
        BYTE, BYTE_SHARE, FLOAT, Glb, LONG, MAXIMUM_GLB_BYTES, Node, SHORT, SHORT_SHARE,
        SIGNED_BYTE_SHARE, SIGNED_SHORT_SHARE, unit,
    },
    rig::names,
    view_file::{
        Result, as_object, bounded, field, number, optional, read_bounded, reject_unknown,
        strict_json,
    },
};
use serde_json::{Map, Value};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
};
use tilewright_render_resources::{
    AgeGroup, BonePose, COARSEST_MODEL_GRID, FINEST_MODEL_GRID, Finish, MAXIMUM_MODEL_BONES,
    MAXIMUM_MODEL_BYTES, MAXIMUM_MODEL_LEVELS, MAXIMUM_MODEL_MOVEMENTS, MAXIMUM_MODEL_NAME_BYTES,
    MAXIMUM_MODEL_POINTS, MAXIMUM_MODEL_POSES, MAXIMUM_MODEL_SURFACES, MAXIMUM_MODEL_TRIANGLES,
    MAXIMUM_MOVEMENT_MILLIS, MAXIMUM_NAMED_POINTS, Model, ModelBone, ModelKind, ModelLevel,
    ModelParts, ModelPoint, ModelSurface, Movement, NamedPoint, PointWeights, STRIDE_STEPS,
};

/// Most nodes of a `.glb` that are bones or above one. Each has a place in each pose.
const MAXIMUM_BONE_NODES: usize = 1_024;
const FORMAT: &str = "tilewright.model-recipe/1";
/// What `rest_from` says if the rest matrices count from no node.
const SCENE: &str = "scene";
/// Where to read more about it.
const REST_HELP: &str = "\"Where the bones rest\" in docs/MODELS.md";
const MAXIMUM_RECIPE_BYTES: u64 = 1024 * 1024;
/// Poses a second, unless the recipe says otherwise.
const USUAL_RATE: u8 = 12;
/// How far a number may be from what it should be before it is refused.
const NEAR: f64 = 0.01;

type Object = Map<String, Value>;

/// Reads the files and makes the model.
pub fn load(recipe: &Path, input: &Path, body: Option<&Path>) -> Result<Model> {
    let recipe = read_bounded(recipe, MAXIMUM_RECIPE_BYTES)?;
    let input = read_bounded(input, MAXIMUM_GLB_BYTES)?;
    let body = body
        .map(|path| {
            let limit = u64::try_from(MAXIMUM_MODEL_BYTES).unwrap_or(u64::MAX);
            let bytes = read_bounded(path, limit)?;
            Model::read(&bytes).map_err(|error| format!("{}: {error}", path.display()))
        })
        .transpose()?;
    make(&recipe, &input, body.as_ref())
}

/// Makes a model of the bytes of a recipe and of a `.glb`. A person younger than an
/// adult must be dressed.
pub fn make(recipe: &[u8], input: &[u8], body: Option<&Model>) -> Result<Model> {
    let recipe = Recipe::read(recipe)?;
    if body.is_some() != (recipe.kind == ModelKind::Piece) {
        return Err("a piece needs --body, and nothing else takes it".to_owned());
    }
    let glb = Glb::parse(input)?;
    agree(&recipe, &glb, body)?;
    let model = Maker::new(&recipe, &glb, body)?.model()?;
    let bones = body.unwrap_or(&model).bones();
    dressed::check(&model, bones, |surface| {
        format!("\"{}\"", recipe.surfaces[surface].0)
    })?;
    Ok(model)
}

/// The age group that `word` says, if it is one.
fn age_group(word: Option<&str>, context: &str) -> Result<AgeGroup> {
    AgeGroup::ALL
        .into_iter()
        .find(|group| Some(group.name()) == word)
        .ok_or_else(|| format!("{context} must be adult, teen or child"))
}

/// Refuses art and recipe that do not say the same about the age. A program that saves
/// a `.glb` can lose the notes in it, and a child must not become an adult that way.
fn agree(recipe: &Recipe, glb: &Glb, body: Option<&Model>) -> Result<()> {
    let noted = glb
        .note("age_group")
        .map(|noted| {
            let context = "the .glb: \"age_group\" in \"extras\" of \"asset\"";
            age_group(noted.as_str(), context)
        })
        .transpose()?;
    let (said, group) = (recipe.age_group, recipe.age_group.unwrap_or_default());
    let name = group.name();
    if group != noted.unwrap_or_default() {
        let art = noted.unwrap_or_default().name();
        return Err(match (said, noted) {
            _ if recipe.kind == ModelKind::Still => {
                format!("the .glb is for a {art}, so it can only be a body or a piece")
            }
            (None, _) => format!(
                "the .glb is for a {art}, but the recipe has no \"age_group\"; \
                 write \"age_group\": \"{art}\" in the recipe"
            ),
            (_, None) => format!(
                "the recipe is for a {name}, but the .glb does not say so; write \"age_group\": \
                 \"{name}\" and \"playable\": false into \"extras\" of its \"asset\", \
                 which some programs lose when they save"
            ),
            _ => format!(
                "the recipe says \"age_group\": \"{name}\" and the .glb \"{art}\"; \
                 correct the wrong one"
            ),
        });
    }
    if let Some(body) = body.filter(|body| body.age_group() != group) {
        return Err(format!(
            "the piece is for the age group {name} and the body for {}; \
             a piece needs a body of its own age group",
            body.age_group().name()
        ));
    }
    let playable = glb.note("playable").and_then(Value::as_bool);
    if group == AgeGroup::Adult {
        // Then the other word is missing or spelt in another way.
        if noted.is_none() && playable == Some(false) {
            return Err(
                "the .glb has \"playable\": false, but no \"age_group\" beside it; write \
                 \"adult\", \"teen\" or \"child\" there"
                    .to_owned(),
            );
        }
        return Ok(());
    }
    if playable != Some(false) {
        return Err(format!(
            "nobody plays a {name}: write \"playable\": false beside \"age_group\" in the .glb"
        ));
    }
    Ok(())
}

struct RecipeMovement {
    name: String,
    clip: String,
    stops: bool,
    stride: u16,
    ages: Vec<AgeGroup>,
}

/// Where a named point is.
enum Spot {
    /// In the axes of the `.glb`, on a bone if the model has any.
    Place([f64; 3], Option<String>),
    /// Where a node of the `.glb` is, and turned as it is.
    Node(String),
}

struct RecipePoint {
    name: String,
    spot: Spot,
    mirrored: bool,
}

/// What the recipe says about the bones of a body.
#[derive(Default)]
struct RecipeBones {
    fine: Vec<String>,
    cloth: Vec<String>,
    /// The lowest bone of the upper body.
    upper_body: Option<String>,
    /// Bones that a piece need not know, in the order in which they came.
    later: Vec<String>,
}

struct Recipe {
    kind: ModelKind,
    age_group: Option<AgeGroup>,
    credits: [String; 3],
    scale: f64,
    /// 1 if the art looks north like the file, -1 if it is to be turned round.
    side: f64,
    grid: u8,
    rate: u8,
    ignore_alpha: bool,
    /// From where the rest matrices count, if the recipe says so.
    rest_from: Option<String>,
    levels: Vec<Vec<String>>,
    /// With the name of the material.
    surfaces: Vec<(String, ModelSurface)>,
    points: Vec<RecipePoint>,
    bones: RecipeBones,
    movements: Vec<RecipeMovement>,
}

pub fn text(object: &Object, key: &str, context: &str) -> Result<String> {
    field(object, key, context)?
        .as_str()
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| format!("{context}: \"{key}\" must be a text"))
}

pub fn flag(object: &Object, key: &str, context: &str) -> Result<bool> {
    match object.get(key) {
        None => Ok(false),
        Some(value) => value
            .as_bool()
            .ok_or_else(|| format!("{context}: \"{key}\" must be true or false")),
    }
}

/// A whole number from `low` to `high`, or `usual` if it is missing.
pub fn small(
    object: &Object,
    key: &str,
    usual: u8,
    low: u8,
    high: u8,
    context: &str,
) -> Result<u8> {
    let Some(value) = object.get(key) else {
        return Ok(usual);
    };
    let wrong = || format!("{context}: \"{key}\" must be a whole number from {low} to {high}");
    let value = bounded(value, "").map_err(|_| wrong())?;
    (low..=high)
        .contains(&value)
        .then_some(value)
        .ok_or_else(wrong)
}

/// A name that a model file can hold.
fn name(name: &str, context: &str) -> Result<()> {
    let word = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_';
    let fits = name.len() <= MAXIMUM_MODEL_NAME_BYTES
        && name.bytes().next().is_some_and(word)
        && name
            .bytes()
            .all(|byte| word(byte) || matches!(byte, b'.' | b'-'));
    fits.then_some(()).ok_or_else(|| {
        format!(
            "{context}: \"{name}\" is no name for a model file: \
             1 to {MAXIMUM_MODEL_NAME_BYTES} of a-z, 0-9, _, . and -, not beginning with . or -"
        )
    })
}

/// A list of the recipe, empty if it is missing.
fn list<'a>(object: &'a Object, key: &str, most: usize) -> Result<&'a [Value]> {
    match object.get(key) {
        None => Ok(&[]),
        Some(value) => value
            .as_array()
            .map(Vec::as_slice)
            .filter(|list| list.len() <= most)
            .ok_or_else(|| format!("recipe: \"{key}\" must be a list of at most {most}")),
    }
}

/// Refuses a name that is twice in a list of the recipe.
fn once<'a>(names: impl Iterator<Item = &'a String>, key: &str) -> Result<()> {
    let mut known = HashSet::new();
    for name in names {
        if !known.insert(name) {
            return Err(format!("recipe: \"{key}\": \"{name}\" is there twice"));
        }
    }
    Ok(())
}

/// The licence, the author or the source.
fn credit(recipe: &Object, key: &str) -> Result<String> {
    let credit = text(recipe, key, "recipe")?;
    if credit.len() > usize::from(u8::MAX) || credit.bytes().any(|byte| byte.is_ascii_control()) {
        return Err(format!(
            "recipe: \"{key}\" must be one line of at most {} bytes",
            u8::MAX
        ));
    }
    Ok(credit)
}

/// A colour as `#rrggbb`, white if it is missing.
fn color(object: &Object, key: &str, context: &str) -> Result<[u8; 3]> {
    let Some(value) = object.get(key) else {
        return Ok([255; 3]);
    };
    let wrong = || format!("{context}: \"{key}\" must be a colour such as \"#c98f2b\"");
    let digits = value
        .as_str()
        .and_then(|text| text.strip_prefix('#'))
        .filter(|digits| digits.len() == 6 && digits.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or_else(wrong)?;
    let number = u32::from_str_radix(digits, 16).map_err(|_| wrong())?;
    let [_, red, green, blue] = number.to_be_bytes();
    Ok([red, green, blue])
}

impl RecipeBones {
    fn read(recipe: &Object) -> Result<Self> {
        let named = |key: &str| names(recipe, key, MAXIMUM_MODEL_BONES, "recipe");
        let bones = Self {
            fine: named("fine")?,
            cloth: named("cloth")?,
            upper_body: optional(recipe, "upper_body")
                .map(|_| text(recipe, "upper_body", "recipe"))
                .transpose()?,
            later: named("later_bones")?,
        };
        once(bones.later.iter(), "later_bones")?;
        Ok(bones)
    }
}

/// The keys that a recipe of every kind can have.
const ALWAYS: [&str; 11] = [
    "format",
    "kind",
    "license",
    "author",
    "source",
    "scale",
    "looks",
    "ignore_alpha",
    "levels",
    "surfaces",
    "named_points",
];

impl Recipe {
    fn read(bytes: &[u8]) -> Result<Self> {
        let value = strict_json(bytes, "the recipe")?;
        let recipe = as_object(&value, "recipe")?;
        if recipe.get("format").and_then(Value::as_str) != Some(FORMAT) {
            return Err(format!("recipe: \"format\" must be \"{FORMAT}\""));
        }
        let kind = match recipe.get("kind").and_then(Value::as_str) {
            Some("still") => ModelKind::Still,
            Some("body") => ModelKind::Body,
            Some("piece") => ModelKind::Piece,
            _ => return Err("recipe: \"kind\" must be still, body or piece".to_owned()),
        };
        let mut known = ALWAYS.to_vec();
        match kind {
            ModelKind::Still => known.push("grid"),
            ModelKind::Body => {
                known.extend(["age_group", "rest_from", "movements", "poses_per_second"]);
                known.extend(["fine", "cloth", "upper_body", "later_bones"]);
            }
            ModelKind::Piece => known.extend(["age_group", "rest_from"]),
        }
        reject_unknown(recipe, &known, "recipe")?;
        let scale = number(field(recipe, "scale", "recipe")?, "recipe: \"scale\"")?;
        if scale <= 0.0 {
            return Err("recipe: \"scale\" must be above 0".to_owned());
        }
        let side = match recipe.get("looks").and_then(Value::as_str) {
            Some("+z") => -1.0,
            Some("-z") => 1.0,
            _ => return Err("recipe: \"looks\" must be \"+z\" or \"-z\"".to_owned()),
        };
        let levels = list(recipe, "levels", MAXIMUM_MODEL_LEVELS)?;
        let movements = list(recipe, "movements", MAXIMUM_MODEL_MOVEMENTS)?;
        if kind != ModelKind::Body && levels.is_empty() {
            return Err("recipe: \"levels\" must name the meshes".to_owned());
        }
        if kind == ModelKind::Body && movements.is_empty() {
            return Err("recipe: a body needs \"movements\"".to_owned());
        }
        let grids = (COARSEST_MODEL_GRID, FINEST_MODEL_GRID);
        let made = Self {
            kind,
            age_group: recipe
                .get("age_group")
                .map(|group| age_group(group.as_str(), "recipe: \"age_group\""))
                .transpose()?,
            credits: [
                credit(recipe, "license")?,
                credit(recipe, "author")?,
                credit(recipe, "source")?,
            ],
            scale,
            side,
            grid: small(
                recipe,
                "grid",
                FINEST_MODEL_GRID,
                grids.0,
                grids.1,
                "recipe",
            )?,
            rate: small(recipe, "poses_per_second", USUAL_RATE, 1, 60, "recipe")?,
            ignore_alpha: flag(recipe, "ignore_alpha", "recipe")?,
            rest_from: optional(recipe, "rest_from")
                .map(|_| text(recipe, "rest_from", "recipe"))
                .transpose()?,
            levels: levels.iter().map(read_level).collect::<Result<_>>()?,
            surfaces: read_surfaces(list(recipe, "surfaces", MAXIMUM_MODEL_SURFACES)?)?,
            points: list(recipe, "named_points", MAXIMUM_NAMED_POINTS)?
                .iter()
                .map(|value| read_point(value, kind))
                .collect::<Result<_>>()?,
            bones: RecipeBones::read(recipe)?,
            movements: movements.iter().map(read_movement).collect::<Result<_>>()?,
        };
        for level in &made.levels {
            once(level.iter(), "levels")?;
        }
        once(made.surfaces.iter().map(|(name, _)| name), "surfaces")?;
        once(made.points.iter().map(|point| &point.name), "named_points")?;
        once(made.movements.iter().map(|m| &m.name), "movements")?;
        let group = made.age_group.unwrap_or_default();
        if let Some(movement) = made.movements.iter().find(|m| !m.ages.contains(&group)) {
            let (called, group) = (&movement.name, group.name());
            return Err(format!(
                "movement \"{called}\" is not for the age group {group}; if it suits a {group}, \
                 write \"age_groups\": [\"{group}\"] there, and if not, leave it out"
            ));
        }
        Ok(made)
    }
}

fn read_level(value: &Value) -> Result<Vec<String>> {
    let wrong = "recipe: each of \"levels\" must be a list of the names of its meshes";
    let names: Option<Vec<String>> =
        value
            .as_array()
            .filter(|names| !names.is_empty())
            .and_then(|names| {
                names
                    .iter()
                    .map(|n| n.as_str().map(str::to_owned))
                    .collect()
            });
    names.ok_or_else(|| wrong.to_owned())
}

fn read_surfaces(values: &[Value]) -> Result<Vec<(String, ModelSurface)>> {
    let mut surfaces: Vec<(String, ModelSurface)> = Vec::new();
    for value in values {
        let surface = as_object(value, "recipe: \"surfaces\"")?;
        let material = text(surface, "material", "recipe: \"surfaces\"")?;
        let context = format!("surface \"{material}\"");
        reject_unknown(
            surface,
            &[
                "material",
                "picture",
                "color",
                "level",
                "area",
                "finish",
                "both_sides",
                "keeps_facing",
                "cut_out",
                "clothes",
                "cover",
                "glow",
                "repeat",
            ],
            &context,
        )?;
        let area = small(surface, "area", 0, 1, 4, &context)?;
        if surface.contains_key("level") != (area > 0) {
            return Err(format!("{context}: \"area\" and \"level\" go together"));
        }
        let finish = match surface.get("finish").map(Value::as_str) {
            None | Some(Some("plain")) => Finish::Plain,
            Some(Some("cloth")) => Finish::Cloth,
            Some(Some("trim")) => Finish::Trim,
            Some(Some("metal")) => Finish::Metal,
            Some(Some("leather")) => Finish::Leather,
            Some(Some("wood")) => Finish::Wood,
            Some(_) => {
                return Err(format!(
                    "{context}: \"finish\" must be plain, cloth, trim, metal, leather or wood"
                ));
            }
        };
        let level = color(surface, "level", &context)?;
        if level.contains(&0) {
            return Err(format!("{context}: \"level\" cannot be 0 in a channel"));
        }
        let made = ModelSurface {
            picture: optional(surface, "picture")
                .map(|_| text(surface, "picture", &context))
                .transpose()?,
            color: color(surface, "color", &context)?,
            level,
            area,
            finish,
            both_sides: flag(surface, "both_sides", &context)?,
            keeps_facing: flag(surface, "keeps_facing", &context)?,
            cut_out: flag(surface, "cut_out", &context)?,
            clothes: flag(surface, "clothes", &context)?,
            cover: flag(surface, "cover", &context)?,
            glow: small(surface, "glow", 0, 0, 255, &context)?,
            repeat: small(surface, "repeat", 1, 1, 255, &context)?,
        };
        if made.keeps_facing && !made.both_sides {
            return Err(format!("{context}: \"keeps_facing\" needs \"both_sides\""));
        }
        if made.cut_out && made.picture.is_none() {
            return Err(format!("{context}: \"cut_out\" needs a \"picture\""));
        }
        if let Some(picture) = &made.picture {
            name(picture, &context)?;
        }
        surfaces.push((material, made));
    }
    Ok(surfaces)
}

fn read_point(value: &Value, kind: ModelKind) -> Result<RecipePoint> {
    let point = as_object(value, "recipe: \"named_points\"")?;
    let called = text(point, "name", "recipe: \"named_points\"")?;
    let context = format!("named point \"{called}\"");
    name(&called, &context)?;
    let mirrored = flag(point, "mirrored", &context)?;
    if point.contains_key("node") {
        reject_unknown(point, &["name", "node", "mirrored"], &context)?;
        return Ok(RecipePoint {
            spot: Spot::Node(text(point, "node", &context)?),
            mirrored,
            name: called,
        });
    }
    let bone = if kind == ModelKind::Still {
        reject_unknown(point, &["name", "place", "mirrored"], &context)?;
        None
    } else {
        reject_unknown(point, &["name", "place", "bone", "mirrored"], &context)?;
        Some(text(point, "bone", &context)?)
    };
    Ok(RecipePoint {
        spot: Spot::Place(three(point, "place", &context)?, bone),
        mirrored,
        name: called,
    })
}

/// Three numbers, such as a place.
pub fn three(object: &Object, key: &str, context: &str) -> Result<[f64; 3]> {
    let wrong = || format!("{context}: \"{key}\" must be three numbers");
    let items = field(object, key, context)?.as_array().ok_or_else(wrong)?;
    let [x, y, z] = items.as_slice() else {
        return Err(wrong());
    };
    Ok([
        number(x, context)?,
        number(y, context)?,
        number(z, context)?,
    ])
}

fn read_movement(value: &Value) -> Result<RecipeMovement> {
    let movement = as_object(value, "recipe: \"movements\"")?;
    let called = text(movement, "name", "recipe: \"movements\"")?;
    let context = format!("movement \"{called}\"");
    name(&called, &context)?;
    reject_unknown(
        movement,
        &["name", "clip", "stops", "stride", "age_groups"],
        &context,
    )?;
    let ages = match movement.get("age_groups") {
        None => vec![AgeGroup::Adult],
        Some(value) => {
            let context = format!("{context}: each of \"age_groups\"");
            value
                .as_array()
                .ok_or_else(|| format!("{context} must be in a list"))?
                .iter()
                .map(|group| age_group(group.as_str(), &context))
                .collect::<Result<_>>()?
        }
    };
    let stride = match movement.get("stride") {
        None => 0,
        Some(value) => {
            let sides = number(value, &context)?;
            let steps = (sides * f64::from(STRIDE_STEPS)).round();
            if !(1.0..=f64::from(u16::MAX)).contains(&steps) {
                return Err(format!(
                    "{context}: \"stride\" must be above 0 and below 256 tile sides"
                ));
            }
            whole::<u16>(steps, "", "a stride")?
        }
    };
    Ok(RecipeMovement {
        clip: text(movement, "clip", &context)?,
        stops: flag(movement, "stops", &context)?,
        stride,
        ages,
        name: called,
    })
}

/// Rounds to a whole number of a small type.
pub fn whole<T: TryFrom<i64>>(value: f64, context: &str, what: &str) -> Result<T> {
    #[allow(clippy::cast_possible_truncation)] // What is too large is refused.
    let number = value.round() as i64;
    T::try_from(number).map_err(|_| format!("{context}: {what} is too large for the file"))
}

/// The letters a name may have in a model file: small ones, and `_` for what is
/// not allowed.
pub fn tidy(name: &str) -> String {
    name.chars()
        .map(|letter| match letter.to_ascii_lowercase() {
            letter @ ('a'..='z' | '0'..='9' | '_' | '.' | '-') => letter,
            _ => '_',
        })
        .collect()
}

/// A bone of the `.glb`.
struct Joint {
    node: usize,
    name: String,
    /// From the model at rest to the bone.
    back: Place,
}

struct Maker<'a> {
    recipe: &'a Recipe,
    glb: &'a Glb,
    nodes: Vec<Node>,
    /// For each node, whether it is a bone or above one.
    carries: Vec<bool>,
    joints: Vec<Joint>,
    /// The number of each joint in the file; none if a body lacks it.
    numbers: Vec<Option<u8>>,
    /// The joints of a body in the order of the file.
    order: Vec<usize>,
    /// From the space of the meshes on bones to the model at rest.
    base: Place,
    parts: ModelParts,
}

impl<'a> Maker<'a> {
    fn new(recipe: &'a Recipe, glb: &'a Glb, body: Option<&Model>) -> Result<Self> {
        let [license, author, source] = recipe.credits.clone();
        let nodes = glb.nodes()?;
        let mut maker = Self {
            recipe,
            glb,
            carries: vec![false; nodes.len()],
            nodes,
            joints: Vec::new(),
            numbers: Vec::new(),
            order: Vec::new(),
            base: UNMOVED,
            parts: ModelParts {
                kind: recipe.kind,
                age_group: recipe.age_group.unwrap_or_default(),
                grid: recipe.grid,
                skeleton: body.map_or([0; 32], Model::skeleton),
                skeleton_bones: body.map_or(0, Model::skeleton_bones),
                least_bones: 0,
                license,
                author,
                source,
                bones: Vec::new(),
                movements: Vec::new(),
                named_points: Vec::new(),
                surfaces: recipe.surfaces.iter().map(|(_, s)| s.clone()).collect(),
                levels: Vec::new(),
                poses: Vec::new(),
                points: Vec::new(),
                weights: Vec::new(),
                corners: Vec::new(),
                blocks: Vec::new(),
            },
        };
        if recipe.kind != ModelKind::Still {
            maker.read_joints()?;
            maker.base = maker.base()?;
            let out = maker.base.back();
            for joint in &mut maker.joints {
                joint.back = joint.back.after(out);
            }
            match body {
                Some(body) => maker.find_joints(body)?,
                None => maker.number_joints()?,
            }
        }
        Ok(maker)
    }

    fn model(mut self) -> Result<Model> {
        self.named_points()?;
        self.shapes()?;
        if self.recipe.kind == ModelKind::Body {
            self.movements()?;
        }
        Model::make(&self.parts).map_err(|error| {
            let name = error.fault.name();
            format!("the model breaks the rule \"{name}\" of docs/MODELS.md")
        })
    }

    /// A place of the `.glb` in the axes and steps of the file.
    fn place(&self, [x, y, z]: [f64; 3], context: &str) -> Result<[i16; 3]> {
        let steps = self.recipe.scale * f64::from(1_u16 << self.recipe.grid);
        let side = self.recipe.side;
        let mut place = [0; 3];
        for (slot, part) in place.iter_mut().zip([side * x, y, side * z]) {
            *slot = whole(part * steps, context, "a place or a move")?;
        }
        Ok(place)
    }

    fn read_joints(&mut self) -> Result<()> {
        let (joints, matrices) = self.glb.skin()?;
        if joints.len() > MAXIMUM_MODEL_BONES {
            return Err(format!("more than {MAXIMUM_MODEL_BONES} bones"));
        }
        let mut nodes = 0;
        for (node, matrix) in joints.into_iter().zip(matrices) {
            let raw = self.glb.name("nodes", node)?;
            let context = format!("bone \"{raw}\"");
            let tidied = tidy(raw);
            name(&tidied, &context)?;
            if self.joints.iter().any(|joint| joint.name == tidied) {
                return Err(format!(
                    "{context}: another bone is called \"{tidied}\" too"
                ));
            }
            let mut next = Some(node);
            // What is marked was looked at with another bone.
            while let Some(index) = next.filter(|index| !self.carries[*index]) {
                self.carries[index] = true;
                nodes += 1;
                if nodes > MAXIMUM_BONE_NODES {
                    return Err(format!(
                        "the bones and what they hang on are more than {MAXIMUM_BONE_NODES} nodes"
                    ));
                }
                let above = self.nodes[index];
                if above.is_scaled() {
                    return Err(format!("{context} is scaled, or what it hangs on is"));
                }
                next = above.parent;
            }
            let back = Place::of_matrix(&matrix)
                .ok_or_else(|| format!("{context} is scaled or stretched at rest"))?;
            self.joints.push(Joint {
                node,
                name: tidied,
                back,
            });
        }
        Ok(())
    }

    /// Whether a node is scaled, or what it hangs on is.
    fn is_scaled(&self, node: usize) -> bool {
        std::iter::successors(Some(node), |node| self.nodes[*node].parent)
            .any(|node| self.nodes[node].is_scaled())
    }

    /// Where a node is without a clip. Scales do not count; bones have none.
    fn at_rest(&self, node: usize) -> Place {
        let mut at = UNMOVED;
        let mut next = Some(node);
        while let Some(index) = next {
            let Node { turn, shift, .. } = self.nodes[index];
            at = Place { turn, shift }.after(at);
            next = self.nodes[index].parent;
        }
        at
    }

    /// The nodes that all bones hang on, the nearest first.
    fn above_all(&self) -> Vec<usize> {
        let ways = self.joints.iter().map(|joint| {
            let above = |node: &usize| self.nodes[*node].parent;
            std::iter::successors(above(&joint.node), above)
        });
        let mut bones = HashMap::new();
        for node in ways.clone().flatten() {
            *bones.entry(node).or_insert(0) += 1;
        }
        let first = ways.take(1).flatten();
        first
            .filter(|node| bones.get(node) == Some(&self.joints.len()))
            .collect()
    }

    /// From where the rest matrices count: a node, or the scene. The recipe says so.
    /// Without its word it is the scene, unless the file speaks against that.
    fn base(&self) -> Result<Place> {
        let nodes = self.glb.list("nodes")?;
        let names = by_name(nodes, |_| true);
        match self.recipe.rest_from.as_deref() {
            Some(SCENE) => return Ok(UNMOVED),
            Some(name) => {
                let context = format!("recipe: \"rest_from\": node \"{name}\"");
                return match names.get(name) {
                    None => Err(format!("{context} is not in the .glb")),
                    Some(None) => Err(format!("{context} is there more than once")),
                    Some(Some(node)) if self.is_scaled(*node) => {
                        Err(format!("{context} is scaled, or what it hangs on is"))
                    }
                    Some(Some(node)) => Ok(self.at_rest(*node)),
                };
            }
            None => {}
        }
        let same = |place: Place| {
            let far = |part: f64| part.abs() > 1e-3;
            !place.turn[..3].iter().any(|part| far(*part))
                && !place.shift.iter().any(|part| far(part * self.recipe.scale))
        };
        let saved: Vec<Place> = self
            .joints
            .iter()
            .map(|joint| self.at_rest(joint.node).after(joint.back))
            .collect();
        let agrees = |base: Place| saved.iter().all(|bone| same(base.back().after(*bone)));
        // Some tools let the matrices count from the mesh.
        let mesh = nodes.iter().position(|node| node.get("skin").is_some());
        let mut outside = self.above_all();
        outside.extend(mesh);
        // A pose moves the bones apart. If all are off by the same, it may be no pose.
        let posed = outside.iter().all(|node| same(self.at_rest(*node)))
            && !saved.first().is_some_and(|first| agrees(*first));
        if posed || agrees(UNMOVED) {
            return Ok(UNMOVED);
        }
        // Good for a word of advice, but not sure: the file may be saved in a pose.
        let bones = self.joints.iter().map(|joint| joint.node);
        for node in outside.into_iter().chain(bones) {
            if agrees(self.at_rest(node))
                && let Ok(name) = self.glb.name("nodes", node)
                && ![SCENE, ""].contains(&name)
                && names.get(name) == Some(&Some(node))
            {
                return Err(format!(
                    "the .glb does not say for sure from where its bones rest; if it was saved with \
                     the model at rest, write \"rest_from\": {} in the recipe; if not, see {REST_HELP}",
                    Value::from(name)
                ));
            }
        }
        Err(format!(
            "the .glb does not show from where its bones rest; write \"rest_from\" in the recipe: \
             \"scene\", which is right for most files, or the name of a node; see {REST_HELP}"
        ))
    }

    /// The joint that a joint hangs on, directly or not.
    fn parent(&self, joint: usize) -> Option<usize> {
        let above = |node: &usize| self.nodes[*node].parent;
        std::iter::successors(above(&self.joints[joint].node), above)
            .find_map(|node| self.joints.iter().position(|joint| joint.node == node))
    }

    fn joint(&self, name: &str, context: &str) -> Result<usize> {
        let found = self.joints.iter().position(|joint| joint.name == name);
        found.ok_or_else(|| format!("{context}: there is no bone \"{name}\""))
    }

    /// The order of a body's bones: that of the skin, but each after its parent, and what
    /// came later at the end.
    fn order(&self, parents: &[Option<usize>]) -> Result<Vec<usize>> {
        let context = "recipe: \"later_bones\"";
        let later = &self.recipe.bones.later;
        let later = later.iter().map(|name| self.joint(name, context));
        let later = later.collect::<Result<Vec<_>>>()?;
        let mut order: Vec<usize> = Vec::with_capacity(self.joints.len());
        let first = self.joints.len() - later.len();
        let ready = |joint: usize, order: &[usize]| {
            !order.contains(&joint) && parents[joint].is_none_or(|parent| order.contains(&parent))
        };
        while order.len() < first {
            let mut all = 0..self.joints.len();
            // A node hangs on nothing below it, so only a later bone can be in the way.
            let next = all.find(|joint| !later.contains(joint) && ready(*joint, &order));
            order.push(next.ok_or_else(|| {
                format!("{context}: another bone hangs on one of them, so it came later too")
            })?);
        }
        for joint in later {
            if !ready(joint, &order) {
                let name = &self.joints[joint].name;
                return Err(format!(
                    "{context}: \"{name}\" comes before the bone it hangs on"
                ));
            }
            order.push(joint);
        }
        if first == 0 {
            return Err(format!(
                "{context}: no bone is left that a piece has to know"
            ));
        }
        Ok(order)
    }

    /// A body's bones are those of the skin.
    fn number_joints(&mut self) -> Result<()> {
        let parents: Vec<_> = (0..self.joints.len()).map(|at| self.parent(at)).collect();
        self.order = self.order(&parents)?;
        self.numbers = vec![None; self.joints.len()];
        for (number, joint) in (0_u8..).zip(&self.order) {
            self.numbers[*joint] = Some(number);
        }
        let said = &self.recipe.bones;
        let mut marks = [const { Vec::new() }; 2];
        for (marks, (key, names)) in marks
            .iter_mut()
            .zip([("fine", &said.fine), ("cloth", &said.cloth)])
        {
            for name in names {
                marks.push(self.joint(name, &format!("recipe: \"{key}\""))?);
            }
        }
        let [fine, cloth] = marks;
        let waist = said.upper_body.as_deref().map(tidy);
        let waist = waist.map(|name| self.joint(&name, "recipe: \"upper_body\""));
        let waist = waist.transpose()?;
        for joint in &self.order {
            let Joint { name, back, .. } = &self.joints[*joint];
            let context = format!("bone \"{name}\"");
            let up = |joint: &usize| parents[*joint];
            self.parts.bones.push(ModelBone {
                name: name.clone(),
                place: self.place(back.back().shift, &context)?,
                parent: parents[*joint].and_then(|parent| self.numbers[parent]),
                fine: fine.contains(joint),
                upper_body: waist.is_some_and(|waist| {
                    std::iter::successors(Some(*joint), up).any(|j| j == waist)
                }),
                cloth: cloth.contains(joint),
            });
        }
        if !said.later.is_empty() {
            self.parts.least_bones = whole_count(self.joints.len() - said.later.len())?;
        }
        Ok(())
    }

    /// A piece's bones are found in the body by their names, and must be at the same
    /// places.
    fn find_joints(&mut self, body: &Model) -> Result<()> {
        for joint in &self.joints {
            let context = format!("bone \"{}\"", joint.name);
            let rest = self.place(joint.back.back().shift, &context)?;
            let mut bones = (0_u8..).zip(body.bones());
            let found = bones.find(|(_, bone)| bone.name == joint.name);
            if let Some((_, bone)) = found {
                let same = |(a, b): (&i16, &i16)| a.abs_diff(*b) <= 1;
                if !bone.place.iter().zip(&rest).all(same) {
                    return Err(format!(
                        "{context} rests at another place than in the body; see \"rest_from\""
                    ));
                }
            }
            self.numbers.push(found.map(|(number, _)| number));
        }
        Ok(())
    }

    fn named_points(&mut self) -> Result<()> {
        for point in &self.recipe.points {
            let context = format!("named point \"{}\"", point.name);
            let (at, joint) = match &point.spot {
                Spot::Place(place, bone) => {
                    let at = Place {
                        shift: *place,
                        ..UNMOVED
                    };
                    let find = |bone: &String| {
                        let named = |joint: &Joint| joint.name == tidy(bone);
                        let found = self.joints.iter().position(named);
                        // A piece can have a bone that the body lacks.
                        found
                            .filter(|joint| self.numbers[*joint].is_some())
                            .ok_or_else(|| format!("{context}: there is no bone \"{bone}\""))
                    };
                    (at, bone.as_ref().map(find).transpose()?)
                }
                Spot::Node(name) => self.spot(name, &context)?,
            };
            let bone = joint.map_or(Some(0), |joint| self.numbers[joint]);
            let bone = bone
                .ok_or_else(|| format!("{context} hangs on a bone which the body does not have"))?;
            let place = self.place(at.shift, &context)?;
            let turn = self.turn(at.turn, &context)?;
            self.parts.named_points.push(NamedPoint {
                name: point.name.clone(),
                place,
                bone,
                mirrored: point.mirrored,
                turn,
            });
        }
        Ok(())
    }

    /// Where a node is with the model at rest, and the joint it hangs on, if the model has
    /// any.
    fn spot(&self, name: &str, context: &str) -> Result<(Place, Option<usize>)> {
        let names = by_name(self.glb.list("nodes")?, |_| true);
        let node = match names.get(name) {
            Some(Some(node)) => *node,
            Some(None) => return Err(format!("{context}: node \"{name}\" is there twice")),
            None => return Err(format!("{context}: there is no node \"{name}\"")),
        };
        if self.recipe.kind == ModelKind::Still {
            return Ok((self.still_place(node, context)?.0, None));
        }
        let mut at = UNMOVED;
        let mut next = Some(node);
        while let Some(node) = next {
            if let Some(joint) = self.joints.iter().position(|joint| joint.node == node) {
                return Ok((self.joints[joint].back.back().after(at), Some(joint)));
            }
            let above = self.nodes[node];
            if above.is_scaled() {
                return Err(format!(
                    "{context}: node \"{name}\" is scaled, or what it hangs on is"
                ));
            }
            at = Place {
                turn: above.turn,
                shift: above.shift,
            }
            .after(at);
            next = above.parent;
        }
        Err(format!("{context}: node \"{name}\" hangs on no bone"))
    }

    /// A turn of the `.glb` as the file has it.
    fn turn(&self, turn: [f64; 4], context: &str) -> Result<[i16; 4]> {
        let side = self.recipe.side;
        let [x, y, z, w] = unit(turn).unwrap_or(turn);
        // Half a turn around the upright changes the signs of x and z. A turn and its
        // negative are the same; the file has the one with w above 0.
        let sign = if w < 0.0 { -1.0 } else { 1.0 };
        let mut turn = [0; 4];
        for (slot, part) in turn.iter_mut().zip([side * x, y, side * z, w]) {
            *slot = whole(part * sign * 32_767.0, context, "a turn")?;
        }
        Ok(turn)
    }

    fn shapes(&mut self) -> Result<()> {
        let mut used = vec![false; self.recipe.surfaces.len()];
        let nodes = by_name(self.glb.list("nodes")?, |node| node.get("mesh").is_some());
        for names in &self.recipe.levels {
            let first = self.parts.points.len();
            let mut corners = vec![Vec::new(); used.len()];
            let mut known = HashMap::new();
            for name in names {
                self.mesh(name, &nodes, &mut known, &mut corners)?;
            }
            let all = self.parts.corners.len() + corners.iter().map(Vec::len).sum::<usize>();
            if all > 3 * MAXIMUM_MODEL_TRIANGLES {
                return Err(format!("more than {MAXIMUM_MODEL_TRIANGLES} triangles"));
            }
            for (used, corners) in used.iter_mut().zip(&corners) {
                *used |= !corners.is_empty();
            }
            let count = |count: usize| whole_count(count);
            self.parts.levels.push(ModelLevel {
                points: count(self.parts.points.len() - first)?,
                corners: corners
                    .iter()
                    .map(|corners| count(corners.len()))
                    .collect::<Result<_>>()?,
            });
            self.parts.corners.extend(corners.into_iter().flatten());
        }
        match self
            .recipe
            .surfaces
            .iter()
            .zip(used)
            .find(|(_, used)| !used)
        {
            Some(((material, _), _)) => Err(format!("surface \"{material}\" is on no mesh")),
            None => Ok(()),
        }
    }

    /// Adds the triangles of a mesh to a level.
    fn mesh(
        &mut self,
        name: &str,
        nodes: &HashMap<&str, Option<usize>>,
        known: &mut HashMap<(ModelPoint, Option<PointWeights>), u16>,
        corners: &mut [Vec<u16>],
    ) -> Result<()> {
        let context = format!("mesh \"{name}\"");
        let index = match nodes.get(name) {
            Some(Some(index)) => *index,
            None => return Err(format!("the .glb has no {context}")),
            Some(None) => return Err(format!("the .glb has more than one {context}")),
        };
        let nodes = self.glb.list("nodes")?;
        let node = as_object(&nodes[index], &context)?;
        // A mesh on bones is placed by them and not by its own node.
        let (at, scale) = if self.recipe.kind == ModelKind::Still {
            if node.contains_key("skin") {
                return Err(format!("{context} hangs on bones, so it is no still thing"));
            }
            self.still_place(index, &context)?
        } else {
            if !node.contains_key("skin") {
                return Err(format!("{context} does not hang on the skeleton"));
            }
            (self.base, 1.0)
        };
        let mesh: usize = bounded(field(node, "mesh", &context)?, &context)?;
        let primitives = self
            .glb
            .list("meshes")?
            .get(mesh)
            .and_then(|mesh| mesh.get("primitives"))
            .and_then(Value::as_array)
            .ok_or_else(|| format!("{context} has no shapes"))?;
        for primitive in primitives {
            let shape = self.shape(as_object(primitive, &context)?, at, scale, &context)?;
            for triangle in shape.triangles {
                let mut numbers = [0; 3];
                for (number, corner) in numbers.iter_mut().zip(triangle) {
                    let row = *shape
                        .rows
                        .get(corner)
                        .ok_or_else(|| format!("{context}: there is no point {corner}"))?;
                    let next = self.parts.points.len();
                    *number = match known.get(&row) {
                        Some(number) => *number,
                        None if next < MAXIMUM_MODEL_POINTS => {
                            let number = whole_count(next)?;
                            self.parts.points.push(row.0);
                            self.parts.weights.extend(row.1);
                            known.insert(row, number);
                            number
                        }
                        None => {
                            return Err(format!("more than {MAXIMUM_MODEL_POINTS} points"));
                        }
                    };
                }
                let [a, b, c] = numbers;
                if a != b && b != c && c != a {
                    corners[shape.surface].extend(numbers);
                }
            }
        }
        Ok(())
    }

    /// Where a node of a still thing is, and how large.
    fn still_place(&self, node: usize, context: &str) -> Result<(Place, f64)> {
        let mut at = UNMOVED;
        let mut scale = 1.0;
        let mut next = Some(node);
        while let Some(index) = next {
            let node = self.nodes[index];
            let [size, second, third] = node.scale;
            let even = |other: f64| (other - size).abs() <= 1e-4 * size;
            if size <= 0.0 || !even(second) || !even(third) {
                return Err(format!(
                    "{context} is stretched or mirrored; apply its scale before the export"
                ));
            }
            at.shift = at.shift.map(|part| part * size);
            at = Place {
                turn: node.turn,
                shift: node.shift,
            }
            .after(at);
            scale *= size;
            next = node.parent;
        }
        Ok((at, scale))
    }

    fn shape(&self, primitive: &Object, at: Place, scale: f64, context: &str) -> Result<Shape> {
        reject_unknown(
            primitive,
            &["attributes", "indices", "material", "mode", "extras"],
            context,
        )?;
        if primitive
            .get("mode")
            .is_some_and(|mode| mode.as_u64() != Some(4))
        {
            return Err(format!("{context} is not made of single triangles"));
        }
        let material = bounded(field(primitive, "material", context)?, context)?;
        let material = self.glb.name("materials", material)?;
        let surface = self
            .recipe
            .surfaces
            .iter()
            .position(|(known, _)| known == material)
            .ok_or_else(|| format!("{context}: the recipe has no surface \"{material}\""))?;
        let look = &self.recipe.surfaces[surface].1;
        let attributes = as_object(field(primitive, "attributes", context)?, context)?;
        let mut known = vec!["POSITION", "NORMAL", "TEXCOORD_0", "COLOR_0"];
        if self.recipe.kind != ModelKind::Still {
            known.extend(["JOINTS_0", "WEIGHTS_0"]);
        }
        reject_unknown(attributes, &known, context)?;
        let accessor =
            |key: &str| -> Result<usize> { bounded(field(attributes, key, context)?, context) };

        let places = self
            .glb
            .accessor::<3>(accessor("POSITION")?, &["VEC3"], &[FLOAT])?;
        let normals = self.glb.accessor::<3>(
            accessor("NORMAL")?,
            &["VEC3"],
            &[FLOAT, SIGNED_BYTE_SHARE, SIGNED_SHORT_SHARE],
        )?;
        let formats = [FLOAT, BYTE_SHARE, SHORT_SHARE];
        let textures = if look.picture.is_some() || look.cover {
            if !attributes.contains_key("TEXCOORD_0") {
                let what = if look.cover { "\"cover\"" } else { "a picture" };
                return Err(format!(
                    "{context}: surface \"{material}\" has {what}, but its points no place in it \
                     (TEXCOORD_0)"
                ));
            }
            let rows = self
                .glb
                .accessor::<2>(accessor("TEXCOORD_0")?, &["VEC2"], &formats)?;
            texture_places(&rows, look.repeat, context)?
        } else {
            vec![[0; 2]; places.len()]
        };
        let shades = if attributes.contains_key("COLOR_0") {
            let rows = self
                .glb
                .accessor::<4>(accessor("COLOR_0")?, &["VEC3", "VEC4"], &formats)?;
            rows.iter()
                .map(|row| self.shade(*row, context))
                .collect::<Result<Vec<_>>>()?
        } else {
            vec![255; places.len()]
        };
        let weights = self.all_weights(attributes, places.len(), context)?;
        let lengths = [normals.len(), textures.len(), shades.len(), weights.len()];
        if lengths.iter().any(|length| *length != places.len()) {
            return Err(format!("{context}: not the same number of everything"));
        }
        let mut rows = Vec::with_capacity(places.len());
        for (index, place) in places.iter().enumerate() {
            let place = turned(at.turn, place.map(|part| part * scale));
            let place = std::array::from_fn(|axis| place[axis] + at.shift[axis]);
            let point = ModelPoint {
                place: self.place(place, context)?,
                shade: shades[index],
                facing: self.facing(turned(at.turn, normals[index]), context)?,
                surface: whole_count(surface)?,
                texture: textures[index],
            };
            rows.push((point, weights[index]));
        }
        let indices = bounded(field(primitive, "indices", context)?, context)?;
        let indices = self
            .glb
            .accessor::<1>(indices, &["SCALAR"], &[BYTE, SHORT, LONG])?;
        if !indices.len().is_multiple_of(3) {
            return Err(format!("{context} ends within a triangle"));
        }
        let index = |[index]: [f64; 1]| whole::<u32>(index, context, "a corner").map(count);
        let triangles = indices
            .chunks_exact(3)
            .map(|three| Ok([index(three[0])?, index(three[1])?, index(three[2])?]))
            .collect::<Result<_>>()?;
        Ok(Shape {
            surface,
            rows,
            triangles,
        })
    }

    /// The weights of all points of a shape, none for a still thing.
    fn all_weights(
        &self,
        attributes: &Object,
        points: usize,
        context: &str,
    ) -> Result<Vec<Option<PointWeights>>> {
        if self.recipe.kind == ModelKind::Still {
            return Ok(vec![None; points]);
        }
        let read = |key: &str, formats: &[_]| {
            let accessor = bounded(field(attributes, key, context)?, context)?;
            self.glb.accessor::<4>(accessor, &["VEC4"], formats)
        };
        let bones = read("JOINTS_0", &[BYTE, SHORT])?;
        let held = read("WEIGHTS_0", &[FLOAT, BYTE_SHARE, SHORT_SHARE])?;
        if bones.len() != held.len() {
            return Err(format!("{context}: not as many bones as weights"));
        }
        bones
            .iter()
            .zip(&held)
            .map(|(bones, held)| self.weights(*bones, *held, context).map(Some))
            .collect()
    }

    fn shade(&self, [red, green, blue, alpha]: [f64; 4], context: &str) -> Result<u8> {
        if (red - green).abs() > NEAR || (red - blue).abs() > NEAR {
            return Err(format!(
                "{context}: COLOR_0 is coloured; it is the shade, so it must be grey"
            ));
        }
        if !self.recipe.ignore_alpha && alpha < 1.0 {
            return Err(format!(
                "{context}: COLOR_0 has alpha, which a model cannot show; see \"ignore_alpha\""
            ));
        }
        whole((red * 255.0).clamp(0.0, 255.0), context, "a shade")
    }

    fn facing(&self, [x, y, z]: [f64; 3], context: &str) -> Result<[i8; 3]> {
        let length = (x * x + y * y + z * z).sqrt();
        if length < 1e-6 {
            return Err(format!("{context}: a point faces nowhere (NORMAL is 0)"));
        }
        let side = self.recipe.side;
        let mut facing = [0; 3];
        for (slot, part) in facing.iter_mut().zip([side * x, y, side * z]) {
            *slot = whole(part / length * 127.0, context, "a direction")?;
        }
        Ok(facing)
    }

    fn weights(&self, bones: [f64; 4], held: [f64; 4], context: &str) -> Result<PointWeights> {
        let sum: f64 = held.iter().sum();
        if (sum - 1.0).abs() > NEAR || held.iter().any(|share| *share < 0.0) {
            return Err(format!(
                "{context}: the weights of a point make {sum:.3} and not 1"
            ));
        }
        let mut weights = PointWeights {
            bones: [0; 4],
            shares: [0; 4],
        };
        let mut left = 255_i16;
        for (slot, share) in weights.shares.iter_mut().zip(held) {
            *slot = whole((share * 255.0).min(255.0), context, "a weight")?;
            left -= i16::from(*slot);
        }
        // What rounding left over goes to the bone that holds the point most.
        if let Some(largest) = weights.shares.iter_mut().max_by_key(|share| **share) {
            *largest = u8::try_from(i16::from(*largest) + left)
                .map_err(|_| format!("{context}: the weights of a point are uneven"))?;
        }
        for ((slot, bone), share) in weights.bones.iter_mut().zip(bones).zip(weights.shares) {
            if share == 0 {
                continue;
            }
            let bone = count(whole::<u32>(bone, context, "a bone")?);
            let number = self
                .numbers
                .get(bone)
                .ok_or_else(|| format!("{context}: there is no bone {bone}"))?;
            *slot = number.ok_or_else(|| {
                let name = &self.joints[bone].name;
                format!("{context} hangs on bone \"{name}\", which the body does not have")
            })?;
        }
        Ok(weights)
    }

    fn movements(&mut self) -> Result<()> {
        for movement in &self.recipe.movements {
            let context = format!("movement \"{}\"", movement.name);
            let clip = self.clip(&movement.clip, &context)?;
            let seconds = clip.end - clip.start;
            if (seconds * 1_000.0).round() > f64::from(MAXIMUM_MOVEMENT_MILLIS) {
                return Err(format!("{context} takes longer than a minute"));
            }
            let rate = f64::from(self.recipe.rate);
            // A clip of one moment is one pose. One that stops shows its end too.
            let least = if movement.stops && seconds > 0.0 {
                2
            } else {
                1
            };
            let poses = whole::<u16>(seconds * rate, &context, "a length")?.max(least);
            if self.parts.poses.len() / self.joints.len().max(1) + usize::from(poses)
                > MAXIMUM_MODEL_POSES
            {
                return Err(format!("more than {MAXIMUM_MODEL_POSES} poses"));
            }
            let spans = if movement.stops {
                poses.saturating_sub(1).max(1)
            } else {
                poses
            };
            for pose in 0..poses {
                let time = clip.start + seconds * f64::from(pose) / f64::from(spans);
                self.pose(&clip, time, &context)?;
            }
            let length = if seconds > 0.0 { seconds } else { 1.0 / rate };
            self.parts.movements.push(Movement {
                name: movement.name.clone(),
                millis: whole::<u16>(length * 1_000.0, &context, "a length")?.max(1),
                poses,
                stride: movement.stride,
                stops: movement.stops,
            });
        }
        Ok(())
    }

    /// Adds the pose of all bones at a time of a clip.
    fn pose(&mut self, clip: &Clip, time: f64, context: &str) -> Result<()> {
        let mut places: HashMap<usize, Place> = HashMap::new();
        for index in self.order.clone() {
            let mut way = Vec::new();
            let mut next = Some(self.joints[index].node);
            while let Some(node) = next.filter(|node| !places.contains_key(node)) {
                way.push(node);
                next = self.nodes[node].parent;
            }
            let mut above = next.and_then(|node| places.get(&node).copied());
            for node in way.into_iter().rev() {
                let own = clip.place(node, self.nodes[node], time);
                let place = above.map_or(own, |above| above.after(own));
                places.insert(node, place);
                above = Some(place);
            }
            let joint = &self.joints[index];
            let moved = above.map_or(joint.back, |place| place.after(joint.back));
            let shift = self.place(moved.shift, context)?;
            let turn = self.turn(moved.turn, context)?;
            self.parts.poses.push(BonePose { turn, shift });
        }
        Ok(())
    }

    /// Reads the animation of a name.
    fn clip(&self, name: &str, context: &str) -> Result<Clip> {
        let mut found = self
            .glb
            .list("animations")?
            .iter()
            .filter(|animation| animation.get("name").and_then(Value::as_str) == Some(name));
        let animation = match (found.next(), found.next()) {
            (Some(animation), None) => as_object(animation, context)?,
            (None, _) => return Err(format!("{context}: the .glb has no clip \"{name}\"")),
            _ => return Err(format!("{context}: more than one clip \"{name}\"")),
        };
        Clip::read(self.glb, animation, name, Some(&self.carries), context)
    }
}

/// The numbers of the nodes that count, by their names; `None` for a name that is
/// there twice.
fn by_name(nodes: &[Value], counts: fn(&Value) -> bool) -> HashMap<&str, Option<usize>> {
    let mut names = HashMap::new();
    for (index, node) in nodes.iter().enumerate().filter(|(_, node)| counts(node)) {
        if let Some(name) = node.get("name").and_then(Value::as_str) {
            let found = names.entry(name).or_insert(Some(index));
            *found = found.filter(|first| *first == index);
        }
    }
    names
}

struct Shape {
    surface: usize,
    rows: Vec<(ModelPoint, Option<PointWeights>)>,
    triangles: Vec<[usize; 3]>,
}

fn whole_count<T: TryFrom<usize>>(count: usize) -> Result<T> {
    T::try_from(count).map_err(|_| "too many points, corners or surfaces".to_owned())
}

fn count(number: u32) -> usize {
    usize::try_from(number).unwrap_or(usize::MAX)
}

/// Places in a picture in 65,536ths of `repeat` pictures. A shape that lies beyond
/// is moved by whole pictures, which nobody sees.
fn texture_places(rows: &[[f64; 2]], repeat: u8, context: &str) -> Result<Vec<[u16; 2]>> {
    let reach = f64::from(repeat);
    let mut places = vec![[0; 2]; rows.len()];
    for axis in 0..2 {
        let low = rows
            .iter()
            .map(|row| row[axis])
            .fold(f64::INFINITY, f64::min);
        let high = rows
            .iter()
            .map(|row| row[axis])
            .fold(f64::NEG_INFINITY, f64::max);
        // On the first copies it stays, also if all of it lies on their last edge.
        let inside = low >= -1e-4 && high <= reach + 1e-4;
        let move_by = if inside { 0.0 } else { (low + 1e-4).floor() };
        let needed = (high - move_by - 1e-4).ceil();
        if needed > reach {
            return Err(format!(
                "{context} runs over the edge of its picture; it needs a \"repeat\" of {needed}"
            ));
        }
        for (place, row) in places.iter_mut().zip(rows) {
            let steps = (row[axis] - move_by) / reach * 65_536.0;
            place[axis] = whole(
                steps.clamp(0.0, 65_535.0),
                context,
                "a place in the picture",
            )?;
        }
    }
    Ok(places)
}
