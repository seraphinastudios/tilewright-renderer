// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! The models and pictures of solid worlds on the card. They are asked for, charged and
//! refused in the order of the CPU reference, whatever is there already.

use crate::load_blob;
use bytemuck::cast_slice;
use std::{
    collections::{HashMap, HashSet, hash_map::Entry},
    sync::Arc,
};
use tilewright_render_api::{Error, TargetLimits};
use tilewright_render_resources::{
    DEFAULT_MAXIMUM_TEXTURE_WORKING_SET_BYTES, MAXIMUM_MODEL_BYTES, MAXIMUM_SCENE_TEXTURES, Model,
    ResourceProvider, ResourceRequest, Rgba8Image, SolidPicture, SurfacePicture,
    add_working_set_bytes, check_surfaces, surface_picture,
};
use tilewright_scene::{SolidModel, TextureIdentity, TextureRect};
use wgpu::util::DeviceExt as _;

/// A model on the card.
pub(super) struct CardModel {
    /// Told apart by this in [`super::shelf::PoseKey`].
    pub number: u64,
    pub model: Model,
    /// [`Model::point_block`] and [`Model::corner_block`].
    pub points: wgpu::Buffer,
    pub corners: wgpu::Buffer,
}

/// A picture and its smaller sizes on the card.
#[derive(Clone)]
pub(super) struct CardPicture {
    pub binding: wgpu::BindGroup,
    pub sizes: u32,
}

/// A model of the scene with its pictures, one for each surface.
pub(super) struct Loaded {
    pub model: Arc<CardModel>,
    pub pictures: Vec<Option<CardPicture>>,
}

/// What a picture shows: a texture as a surface takes it, or one frame of one.
#[derive(Clone, Copy, Eq, Hash, PartialEq)]
enum PictureKey {
    Surface(SurfacePicture),
    Frame(TextureIdentity, TextureRect),
}

impl PictureKey {
    const fn texture(&self) -> TextureIdentity {
        match self {
            Self::Surface((texture, ..)) | Self::Frame(texture, _) => *texture,
        }
    }
}

/// Something that is kept until there is no room for it.
struct Held<T> {
    what: T,
    bytes: u64,
    /// The bytes of the texture it is from, which the scene is charged for.
    charge: u64,
    /// The frame that last needed it.
    used: u64,
}

/// What solid worlds keep on the card and beside it.
#[derive(Default)]
pub(super) struct Kept {
    models: HashMap<TextureIdentity, Held<Arc<CardModel>>>,
    pictures: HashMap<PictureKey, Held<CardPicture>>,
    /// Decoded textures from which frames are taken, as more of them may follow.
    sheets: HashMap<TextureIdentity, Held<Arc<Rgba8Image>>>,
    numbers: u64,
    frame: u64,
}

impl Kept {
    /// Frees what this frame did not need, the oldest first, while there is more than
    /// a scene's textures may take.
    /// Before a frame begins, that is what the last one did not need.
    pub fn tidy(&mut self) {
        fn all<K, T>(kept: &HashMap<K, Held<T>>) -> impl Iterator<Item = (u64, u64)> + '_ {
            kept.values().map(|held| (held.used, held.bytes))
        }
        let ages = || {
            all(&self.models)
                .chain(all(&self.pictures))
                .chain(all(&self.sheets))
        };
        let mut bytes: u64 = ages().map(|(_, bytes)| bytes).sum();
        let mut count = ages().count();
        let over = |bytes, count| {
            bytes > DEFAULT_MAXIMUM_TEXTURE_WORKING_SET_BYTES || count > MAXIMUM_SCENE_TEXTURES
        };
        if !over(bytes, count) {
            return;
        }
        let mut old: Vec<_> = ages().filter(|(used, _)| *used < self.frame).collect();
        old.sort_unstable();
        let mut limit = 0;
        for (used, own) in old {
            // All of one age go together.
            if used > limit && !over(bytes, count) {
                break;
            }
            limit = used;
            bytes -= own;
            count -= 1;
        }
        self.models.retain(|_, held| held.used > limit);
        self.pictures.retain(|_, held| held.used > limit);
        self.sheets.retain(|_, held| held.used > limit);
    }
}

/// What the solid world of a frame takes from the scene's working set, before its
/// interface is loaded.
#[derive(Default)]
pub(crate) struct Charged {
    pub(crate) bytes: u64,
    pub(crate) textures: HashSet<TextureIdentity>,
    models: HashSet<TextureIdentity>,
    /// Resources asked for, and bytes sent to the card.
    pub(crate) requests: u64,
    pub(crate) uploaded: u64,
}

impl Charged {
    fn charge(&mut self, bytes: u64) -> Result<(), Error> {
        self.bytes = add_working_set_bytes(self.bytes, bytes).map_err(|_| Error::LimitExceeded)?;
        Ok(())
    }

    fn charge_texture(&mut self, key: TextureIdentity, bytes: u64) -> Result<(), Error> {
        if self.textures.insert(key) {
            self.charge(bytes)?;
        }
        Ok(())
    }
}

/// Loads for one frame.
pub(super) struct Loader<'a> {
    pub device: &'a wgpu::Device,
    pub queue: &'a wgpu::Queue,
    pub layout: &'a wgpu::BindGroupLayout,
    pub resources: &'a dyn ResourceProvider,
    pub limits: TargetLimits,
    pub kept: &'a mut Kept,
    pub charged: Charged,
    /// The textures decoded in this frame.
    decoded: HashMap<TextureIdentity, Arc<Rgba8Image>>,
}

impl<'a> Loader<'a> {
    pub fn new(
        device: &'a wgpu::Device,
        queue: &'a wgpu::Queue,
        layout: &'a wgpu::BindGroupLayout,
        resources: &'a dyn ResourceProvider,
        limits: TargetLimits,
        kept: &'a mut Kept,
    ) -> Self {
        kept.frame += 1;
        Self {
            device,
            queue,
            layout,
            resources,
            limits,
            kept,
            charged: Charged::default(),
            decoded: HashMap::new(),
        }
    }

    /// A model of the scene and the pictures of its surfaces.
    pub fn load(&mut self, named: &SolidModel) -> Result<Loaded, Error> {
        let model = self.model(named.model)?;
        check_surfaces(&model.model, named).map_err(Error::Resource)?;
        let mut pictures = Vec::with_capacity(named.textures.len());
        for (surface, texture) in model.model.surfaces().iter().zip(&named.textures) {
            let key = surface_picture(surface, *texture).map_err(Error::Resource)?;
            let picture = key.map(|key| self.picture(PictureKey::Surface(key)));
            pictures.push(picture.transpose()?);
        }
        Ok(Loaded { model, pictures })
    }

    /// One frame of a texture.
    pub fn frame(
        &mut self,
        texture: TextureIdentity,
        frame: TextureRect,
    ) -> Result<CardPicture, Error> {
        self.picture(PictureKey::Frame(texture, frame))
    }

    fn model(&mut self, key: TextureIdentity) -> Result<Arc<CardModel>, Error> {
        let first = self.charged.models.insert(key);
        if let Some(held) = self.kept.models.get_mut(&key) {
            held.used = self.kept.frame;
            if first {
                self.charged.charge(held.charge)?;
            }
            return Ok(held.what.clone());
        }
        let blob = self
            .resources
            .load(ResourceRequest {
                id: key.0,
                revision: key.1,
                digest: key.2,
                maximum_bytes: MAXIMUM_MODEL_BYTES,
            })
            .map_err(|error| Error::Resource(error.to_string()))?;
        let charge = blob.bytes().len() as u64;
        self.charged.charge(charge)?;
        let model =
            Model::read(blob.bytes()).map_err(|error| Error::Resource(error.to_string()))?;
        let buffer = |contents, usage| {
            self.device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("Tilewright model"),
                    contents,
                    usage,
                })
        };
        let points = buffer(model.point_block(), wgpu::BufferUsages::VERTEX);
        let corners = buffer(model.corner_block(), wgpu::BufferUsages::INDEX);
        let sent = points.size() + corners.size();
        self.charged.requests += 1;
        self.charged.uploaded += sent;
        self.kept.numbers += 1;
        // Only a browser's buffers stay on one thread, and there is only one there.
        #[allow(clippy::arc_with_non_send_sync)]
        let what = Arc::new(CardModel {
            number: self.kept.numbers,
            model,
            points,
            corners,
        });
        self.kept.models.insert(
            key,
            Held {
                what: what.clone(),
                bytes: charge + sent,
                charge,
                used: self.kept.frame,
            },
        );
        Ok(what)
    }

    fn picture(&mut self, key: PictureKey) -> Result<CardPicture, Error> {
        let texture = key.texture();
        if let Some(held) = self.kept.pictures.get_mut(&key) {
            held.used = self.kept.frame;
            self.charged.charge_texture(texture, held.charge)?;
            return Ok(held.what.clone());
        }
        let image = self.image(texture, matches!(key, PictureKey::Frame(..)))?;
        let picture = match key {
            PictureKey::Surface((_, cut_out, repeats)) => {
                SolidPicture::new(image.as_ref(), cut_out, repeats)
            }
            PictureKey::Frame(_, frame) => SolidPicture::of_frame(image.as_ref(), frame)
                .map_err(|error| Error::Resource(format!("solid scene: {error}")))?,
        };
        let what = self.upload(&picture);
        self.kept.pictures.insert(
            key,
            Held {
                what: what.clone(),
                bytes: picture.bytes(),
                charge: image.pixels().len() as u64,
                used: self.kept.frame,
            },
        );
        Ok(what)
    }

    /// A decoded texture, kept for later frames if it is a `sheet`.
    fn image(&mut self, key: TextureIdentity, sheet: bool) -> Result<Arc<Rgba8Image>, Error> {
        let bytes = |image: &Rgba8Image| image.pixels().len() as u64;
        let image = if let Some(held) = self.kept.sheets.get_mut(&key) {
            held.used = self.kept.frame;
            self.charged.charge_texture(key, held.charge)?;
            held.what.clone()
        } else {
            match self.decoded.entry(key) {
                Entry::Occupied(entry) => entry.get().clone(),
                Entry::Vacant(entry) => {
                    let blob = load_blob(key, self.resources)?;
                    // An envelope holds a 12-byte header before its pixels.
                    let incoming = (blob.bytes().len() as u64).saturating_sub(12);
                    self.charged.charge_texture(key, incoming)?;
                    let TargetLimits {
                        maximum_dimension,
                        maximum_pixels,
                    } = self.limits;
                    let image = Rgba8Image::decode(&blob, maximum_dimension, maximum_pixels)
                        .map_err(|error| Error::Resource(error.to_string()))?;
                    self.charged.requests += 1;
                    entry.insert(Arc::new(image)).clone()
                }
            }
        };
        if sheet && !self.kept.sheets.contains_key(&key) {
            let held = Held {
                what: image.clone(),
                bytes: bytes(&image),
                charge: bytes(&image),
                used: self.kept.frame,
            };
            self.kept.sheets.insert(key, held);
        }
        Ok(image)
    }

    fn upload(&mut self, picture: &SolidPicture) -> CardPicture {
        let sizes = u32::try_from(picture.sizes().len()).unwrap_or(1);
        let extent = |width, height| wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let whole = picture.sizes().next();
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Tilewright solid picture"),
            size: whole.map_or_else(wgpu::Extent3d::default, |(width, height, _)| {
                extent(width, height)
            }),
            mip_level_count: sizes,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        for (level, (width, height, texels)) in (0..).zip(picture.sizes()) {
            self.queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &texture,
                    mip_level: level,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                cast_slice(texels),
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(width * 4),
                    rows_per_image: Some(height),
                },
                extent(width, height),
            );
        }
        self.charged.uploaded += picture.bytes();
        CardPicture {
            binding: bind_picture(self.device, self.layout, &texture),
            sizes,
        }
    }
}

pub(super) fn bind_picture(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    texture: &wgpu::Texture,
) -> wgpu::BindGroup {
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("Tilewright solid picture binding"),
        layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::TextureView(&view),
        }],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only what frames did not need for longest goes, and not before there is too much.
    #[test]
    fn the_oldest_goes_when_there_is_too_much() {
        let digest = tilewright_render_testkit::synthetic_digest();
        let request = ResourceRequest {
            id: tilewright_scene::ResourceId(1),
            revision: 1,
            digest,
            maximum_bytes: 100,
        };
        let bytes = tilewright_render_testkit::synthetic_resource().to_vec();
        let blob = tilewright_render_resources::ResourceBlob::for_request(request, bytes);
        let image = Arc::new(Rgba8Image::decode(&blob.unwrap(), 2, 4).unwrap());
        let sheet = |used, mib: u64| Held {
            what: image.clone(),
            bytes: mib << 20,
            charge: 0,
            used,
        };
        let name = |id| (tilewright_scene::ResourceId(id), 1, digest);
        let left = |sheets: &[(u64, u64)], frame| {
            let mut kept = Kept {
                frame,
                ..Kept::default()
            };
            for (id, (used, mib)) in (1..).zip(sheets) {
                kept.sheets.insert(name(id), sheet(*used, *mib));
            }
            kept.tidy();
            let mut left: Vec<_> = kept.sheets.keys().map(|(id, ..)| id.0).collect();
            left.sort_unstable();
            left
        };
        assert_eq!(left(&[(1, 100), (2, 100), (3, 56)], 9), [1, 2, 3]);
        assert_eq!(left(&[(1, 100), (2, 100), (3, 57)], 9), [2, 3]);
        assert_eq!(left(&[(2, 100), (1, 100), (1, 57)], 9), [1]);
        // What this frame needs stays.
        assert_eq!(left(&[(9, 200), (9, 100), (8, 1)], 9), [1, 2]);
    }

    /// Two worlds in turn, each of which takes all the room there is.
    #[test]
    fn a_world_makes_room_for_the_next() {
        use tilewright_render_api::{RenderRequest, Renderer as _};
        use tilewright_render_testkit::{
            SolidCase, SolidCases, SolidStreet, offscreen_target, solid_scene,
        };
        let new = || crate::tests::open_renderer(offscreen_target(240, 160));
        let Ok(mut card) = new() else {
            eprintln!("skipping worlds in turn: no supported adapter");
            return;
        };
        let street = SolidStreet::new().unwrap();
        let mut cases = SolidCases::new();
        let case = cases.scene(&SolidCase::all()[0], true).unwrap();
        let worlds = [
            (
                street.scene(20, 0, SolidStreet::camera(0)),
                street.provider(),
            ),
            (case, cases.provider()),
        ];
        let worlds = worlds.map(|(solid, resources)| {
            let scene = solid_scene(solid, 240, 160).unwrap();
            let request = RenderRequest {
                scene: &scene,
                resources: resources.clone(),
            };
            let alone = new().unwrap().render(request).unwrap();
            (scene, resources, alone)
        });
        for (scene, resources, alone) in worlds.iter().chain(&worlds).chain(&worlds) {
            let request = RenderRequest {
                scene,
                resources: resources.clone(),
            };
            let shown = card.render(request).unwrap();
            assert!(shown.rgba8 == alone.rgba8 && shown.solid == alone.solid);
            // Nothing of the world before is left.
            assert_eq!(
                shown.metrics.resource_requests,
                alone.metrics.resource_requests
            );
            let kept = &mut card.solid.as_mut().unwrap().kept;
            let most = DEFAULT_MAXIMUM_TEXTURE_WORKING_SET_BYTES;
            kept.models.values_mut().for_each(|held| held.bytes = most);
            kept.pictures
                .values_mut()
                .for_each(|held| held.bytes = most);
            kept.sheets.values_mut().for_each(|held| held.bytes = most);
        }
    }
}
