// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Whether the models and textures of a solid scene are what its things need. Every
//! renderer refuses the same scenes with the same words.

use crate::{Model, ModelKind, ModelSurface};
use tilewright_scene::{SolidModel, SolidThing, TextureIdentity};

/// How a surface shows a texture: which one, whether its alpha counts, and whether it
/// goes on past its edges. Surfaces for which all three are alike share a
/// [`SolidPicture`](crate::SolidPicture).
pub type SurfacePicture = (TextureIdentity, bool, bool);

fn unfit(what: &str) -> String {
    format!("solid scene: {what}")
}

/// Whether a model has as many surfaces as the scene gives it textures.
///
/// # Errors
/// Says so if not.
pub fn check_surfaces(model: &Model, named: &SolidModel) -> Result<(), String> {
    if model.surfaces().len() == named.textures.len() {
        Ok(())
    } else {
        Err(unfit("a model needs one texture for each surface"))
    }
}

/// How a surface shows the texture that the scene gives it, or `None` if it has only a
/// colour.
///
/// # Errors
/// Says so if one of the two has a picture and the other has not.
pub fn surface_picture(
    surface: &ModelSurface,
    texture: Option<TextureIdentity>,
) -> Result<Option<SurfacePicture>, String> {
    match (&surface.picture, texture) {
        (None, None) => Ok(None),
        (Some(_), Some(texture)) => Ok(Some((texture, surface.cut_out, surface.repeat > 1))),
        _ => Err(unfit(
            "a surface has a picture and no texture, or no picture and one",
        )),
    }
}

/// The body that holds a thing, by its place among the scene's models, and its pose.
/// `None` for a still thing. `models` are those of the scene, in its order.
///
/// # Errors
/// Says what does not fit.
///
/// # Panics
/// For a thing that [`with_solid`](tilewright_scene::SceneBundle::with_solid) refuses,
/// or for fewer `models` than the scene has.
pub fn thing_pose<'a>(
    thing: &SolidThing,
    models: impl Fn(usize) -> &'a Model,
) -> Result<Option<(u32, u16)>, String> {
    let model = models(thing.model as usize);
    let body = match (model.kind(), thing.body) {
        (ModelKind::Still, None) if thing.pose == 0 => return Ok(None),
        (ModelKind::Still, None) => return Err(unfit("a still thing has no poses")),
        (ModelKind::Body, None) => thing.model,
        (ModelKind::Piece, Some(body)) => {
            model
                .fits(models(body as usize))
                .map_err(|error| unfit(&error.to_string()))?;
            body
        }
        (ModelKind::Piece, None) => return Err(unfit("a piece needs a body")),
        _ => return Err(unfit("only a piece hangs on a body")),
    };
    if usize::from(thing.pose) >= models(body as usize).pose_count() {
        return Err(unfit("the body has no such pose"));
    }
    Ok(Some((body, thing.pose)))
}
