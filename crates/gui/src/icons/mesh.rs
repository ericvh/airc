//! Keep the triangles of unchanged controls across consecutive frames.
use std::cell::RefCell;
use std::sync::Arc;

use egui::{
    Mesh, Painter, Pos2, Shape,
    cache::{ComputerMut, FrameCache},
    emath::OrderedFloat,
    epaint::{TessellationOptions, Tessellator},
    pos2,
};

use super::{
    Duotone, Icon,
    outlined::{Outlined, Surface},
    settings::Glyph as Destination,
};

#[derive(Clone, Copy, Hash)]
pub(super) enum Design {
    Control(Icon),
    Destination(Destination),
}

#[derive(Clone, Copy, Hash)]
struct Glyph {
    design: Design,
    x: OrderedFloat<f32>,
    y: OrderedFloat<f32>,
    size: OrderedFloat<f32>,
    tones: Duotone,
    scale: OrderedFloat<f32>,
    feather: OrderedFloat<f32>,
}

#[derive(Default)]
struct Triangles;

struct MeshSurface {
    scale: f32,
    drawing: RefCell<(Tessellator, Mesh)>,
}

impl Surface for MeshSurface {
    fn add(&self, shape: Shape) {
        let (tessellator, mesh) = &mut *self.drawing.borrow_mut();
        tessellator.tessellate_shape(shape, mesh);
    }

    fn pixels_per_point(&self) -> f32 {
        self.scale
    }
}

impl ComputerMut<Glyph, Arc<Mesh>> for Triangles {
    fn compute(&mut self, glyph: Glyph) -> Arc<Mesh> {
        // Glyphs are paths only. They use no font UVs or texture atlas discs.
        let options = TessellationOptions {
            feathering: glyph.feather.0 > 0.,
            feathering_size_in_pixels: glyph.feather.0,
            ..Default::default()
        };
        let tessellator = Tessellator::new(glyph.scale.0, options, [1, 1], Vec::new());
        let surface = MeshSurface {
            scale: glyph.scale.0,
            drawing: RefCell::new((tessellator, Mesh::default())),
        };
        let center = pos2(glyph.x.0, glyph.y.0);
        let outline = Outlined::new(&surface, center, glyph.size.0, glyph.tones);
        match glyph.design {
            Design::Control(icon) => outline.icon(icon),
            Design::Destination(glyph) => outline.settings(glyph),
        }
        Arc::new(surface.drawing.into_inner().1)
    }
}

pub(super) fn paint(painter: &Painter, design: Design, center: Pos2, size: f32, tones: Duotone) {
    if !painter.is_visible() {
        return;
    }
    let scale = painter.pixels_per_point();
    let mesh = painter.ctx().memory_mut(|mem| {
        let options = mem.options.tessellation_options;
        let key = Glyph {
            design,
            x: OrderedFloat(center.x),
            y: OrderedFloat(center.y),
            size: OrderedFloat(size),
            tones,
            scale: OrderedFloat(scale),
            feather: OrderedFloat(if options.feathering {
                options.feathering_size_in_pixels
            } else {
                0.
            }),
        };
        mem.caches
            .cache::<FrameCache<Arc<Mesh>, Triangles>>()
            .get(key)
            .clone()
    });
    painter.add(Shape::Mesh(mesh));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{MUTED, SURFACE, TEXT};
    use egui::{Context, RawInput, epaint::Primitive};

    #[test]
    fn cached_controls_draw_the_same_triangles_as_the_design_paths() {
        let ctx = Context::default();
        let reference = Context::default();
        for (scale, ink, x, feathering) in [
            (1., TEXT, 24., true),
            (2., TEXT, 24., true),
            (2., MUTED, 24., true),
            (2., MUTED, 25., true),
            (2., MUTED, 25., false),
        ] {
            for context in [&ctx, &reference] {
                context.tessellation_options_mut(|options| options.feathering = feathering);
            }
            let tones = Duotone::on(ink, SURFACE);
            let center = pos2(x, 24.);
            let frame = |cached| {
                let mut input = RawInput::default();
                input
                    .viewports
                    .entry(input.viewport_id)
                    .or_default()
                    .native_pixels_per_point = Some(scale);
                let context = if cached { &ctx } else { &reference };
                let mut out = context.run_ui(input, |ui| {
                    for (icon, _) in Icon::sheet() {
                        if cached {
                            icon.paint_duotone(ui.painter(), center, 17., tones);
                        } else {
                            Outlined::new(ui.painter(), center, 17., tones).icon(icon);
                        }
                    }
                    for (glyph, _) in Destination::SHEET {
                        if cached {
                            glyph.paint(ui.painter(), center, 17., tones);
                        } else {
                            Outlined::new(ui.painter(), center, 17., tones).settings(glyph);
                        }
                    }
                });
                out.textures_delta.clear();
                out
            };
            let first = frame(true);
            let second = frame(true);
            let meshes = |output: &egui::FullOutput| {
                output
                    .shapes
                    .iter()
                    .filter_map(|s| {
                        if let Shape::Mesh(mesh) = &s.shape {
                            Some(mesh.clone())
                        } else {
                            None
                        }
                    })
                    .collect::<Vec<_>>()
            };
            let initial = meshes(&first);
            let hits = meshes(&second);
            assert_eq!(
                initial.len(),
                Icon::sheet().len() + Destination::SHEET.len()
            );
            assert_eq!(hits.len(), initial.len());
            assert!(initial.iter().zip(&hits).all(|(a, b)| Arc::ptr_eq(a, b)));
            let triangles = |ctx: &Context, out: egui::FullOutput| {
                ctx.tessellate(out.shapes, out.pixels_per_point)
                    .into_iter()
                    .map(|p| {
                        let Primitive::Mesh(mesh) = p.primitive else {
                            panic!("expected only glyphs")
                        };
                        (p.clip_rect, mesh)
                    })
                    .collect::<Vec<_>>()
            };
            assert!(
                triangles(&ctx, first) == triangles(&reference, frame(false)),
                "scale {scale}, ink {ink:?}, x {x}, feathering {feathering}"
            );
        }
    }
}
