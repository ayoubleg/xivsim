//! Deterministic owner PointLight effectors (`1403c89c0`, gather `1403b2390`).
use xivsim_xivformats::avfx::chunk::ChunkList;
use xivsim_xivformats::avfx::{AvfxFile, Curve3, CurveColor, Effector};

use crate::curve::{ColorDef, Curve3Def, KeyCurve};
use crate::def::{raw_curve, raw_int};
use crate::instance::{EffectInstance, Node};
use crate::math::{compose, rot_matrix, Vec3, Xform};

#[derive(Clone, Debug)]
pub(crate) struct OwnerLights {
    slots: [bool; 2],
    effectors: Vec<Option<PointLight>>,
}

#[derive(Clone, Debug)]
struct PointLight {
    color: ColorDef,
    distance_scale: KeyCurve,
    position: Curve3Def,
    rotation: Curve3Def,
    coord_order: i64,
    rot_order: i64,
    falloff: f32,
}

#[derive(Clone, Copy)]
struct Sample {
    position: Vec3,
    color: [f32; 3],
    reach: f32,
}

impl PointLight {
    fn new(effector: &Effector) -> Option<Self> {
        if effector.kind != 0 {
            return None;
        }
        let data = effector.raw.child("Data")?;
        let color = ColorDef::new(CurveColor::from(Some(data), "Col").as_ref());
        let position = Curve3Def::new(Curve3::from(Some(data), "Pos").as_ref());
        let rotation = Curve3Def::new(Curve3::from(Some(data), "Rot").as_ref());
        // A renderer query never consumes the shared runtime RNG. Effects with
        // random records need rolls at the effector's actual creation instead.
        if color
            .ran
            .iter()
            .chain([&color.rbri])
            .chain(&position.r)
            .chain(&rotation.r)
            .any(KeyCurve::present)
        {
            return None;
        }
        let falloff = match raw_int(data, "Attn").unwrap_or(0) {
            0 => 1.0,
            1 => 2.0,
            2 => 3.0,
            _ => return None,
        };
        Some(Self {
            color,
            distance_scale: KeyCurve::new(raw_curve(data, "DstS").as_ref()),
            position,
            rotation,
            coord_order: i64::from(effector.coord_order),
            rot_order: i64::from(effector.rot_order),
            falloff,
        })
    }

    fn sample(&self, age: f64, life: f64, parent: &Xform, strength: f64) -> Option<Sample> {
        let dst = self.distance_scale.eval(age, life, 0.0) as f32;
        let color = &self.color;
        let alpha = color.a.eval(age, life, 1.0) * color.scl[3].eval(age, life, 1.0);
        let power = color.bri.eval(age, life, 1.0) * alpha * strength;
        let mut rgb = color.rgb.eval(age);
        for (c, scale) in rgb.iter_mut().zip(&color.scl) {
            *c *= scale.eval(age, life, 1.0) * power;
        }
        let rgb = rgb.map(|c| c as f32);
        let max_rgb = rgb[0].max(rgb[1]).max(rgb[2]);
        if !(max_rgb > 0.0 && dst > 0.0 && rgb.iter().all(|c| c.is_finite()) && dst.is_finite()) {
            return None;
        }
        // The raw light record puts DstS in its first vec4's w. The shader
        // uses the computed reach in the second vec4's w instead.
        let reach = (max_rgb / (dst * (3.0 / 255.0))).powf(1.0 / self.falloff);
        let pos = Vec3::from_arr(self.position.eval_plain(age, [0.0; 3]));
        let rot = Vec3::from_arr(self.rotation.eval_plain(age, [0.0; 3]));
        let local = compose(
            Vec3::ONE,
            &rot_matrix(rot, self.rot_order),
            pos,
            self.coord_order,
        );
        Some(Sample {
            position: parent.xform(local.origin),
            color: rgb,
            reach,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::def::EffectDef;
    use crate::emitter::{EmitterInst, TopLevel};
    use crate::instance::{Slot, SpawnParams};
    use crate::math::Basis;
    use xivsim_xivformats::avfx::chunk::Tag;

    fn chunk(name: &str, bytes: &[u8]) -> Vec<u8> {
        let mut out = Tag::from_name(name).0.to_vec();
        out.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
        out.extend_from_slice(bytes);
        out.resize(out.len().next_multiple_of(4), 0);
        out
    }

    fn node(name: &str, kids: &[Vec<u8>]) -> Vec<u8> {
        chunk(name, &kids.concat())
    }

    fn integer(name: &str, value: i32) -> Vec<u8> {
        chunk(name, &value.to_le_bytes())
    }

    fn keys(name: &str, values: &[(i16, [f32; 3])]) -> Vec<u8> {
        let mut bytes = Vec::new();
        for (frame, value) in values {
            bytes.extend_from_slice(&frame.to_le_bytes());
            bytes.extend_from_slice(&1i16.to_le_bytes());
            for component in value {
                bytes.extend_from_slice(&component.to_le_bytes());
            }
        }
        node(name, &[chunk("Keys", &bytes)])
    }

    fn constant(name: &str, value: f32) -> Vec<u8> {
        keys(name, &[(0, [0.0, 0.0, value])])
    }

    fn test_instance(a: i32, b: i32) -> EffectInstance {
        let effector = |x| {
            let rgb = keys(
                "RGB",
                &[
                    (6, [0.0; 3]),
                    (100, [27.0 / 255.0, 96.0 / 255.0, 1.0]),
                    (500, [0.0; 3]),
                ],
            );
            node(
                "Efct",
                &[
                    integer("EfVT", 0),
                    node(
                        "Data",
                        &[
                            node("Col", &[rgb, constant("Bri", 8.0)]),
                            node("Pos", &[constant("X", x), constant("Y", 1.8)]),
                            constant("DstS", 10.0),
                            integer("Attn", 1),
                        ],
                    ),
                ],
            )
        };
        let emitter = |index| {
            node(
                "Emit",
                &[
                    integer("EfNo", index),
                    node("Life", &[chunk("Val", &500.0f32.to_le_bytes())]),
                ],
            )
        };
        let data = node(
            "AVFX",
            &[
                integer("PL1S", a),
                integer("PL2S", b),
                effector(-3.0),
                effector(3.0),
                emitter(0),
                emitter(1),
            ],
        );
        let def = EffectDef::new(AvfxFile::parse(&data).unwrap());
        let host = Xform::new(Basis::IDENTITY, Vec3::new(10.0, 5.0, 2.0));
        let mut instance = EffectInstance::new(
            0,
            def,
            SpawnParams {
                host,
                ..Default::default()
            },
            0,
        );
        instance.t = 700.0;
        for (index, age) in [100.0, 0.0].into_iter().enumerate() {
            let mut emitter =
                EmitterInst::new(&instance.def.emitters[index], None, TopLevel::default());
            emitter.ran = true;
            emitter.t = age;
            instance.slots.push(Some(Slot {
                node: Node::Emitter(emitter),
                parent: None,
                children: Vec::new(),
                queued: false,
                serial: index as u64,
                top: index,
            }));
        }
        instance
    }

    #[test]
    fn samples_each_emitter_clock_and_packs_the_computed_reach() {
        let mut instance = test_instance(3, 3);
        let lights = instance.owner_point_lights();
        assert_eq!(lights[0], [7.0, 6.8, 2.0, 0.0]);
        assert_eq!(lights[1][2], 8.0);
        assert!((lights[1][3] - 68.0_f32.sqrt()).abs() < 1e-5);
        assert_eq!(&lights[2..], &[[0.0; 4]; 2]);

        for (slot, age) in instance.slots.iter_mut().zip([501.0, 100.0]) {
            let Node::Emitter(emitter) = &mut slot.as_mut().unwrap().node else {
                unreachable!()
            };
            emitter.t = age;
        }
        let lights = instance.owner_point_lights();
        assert_eq!(lights[0], [13.0, 6.8, 2.0, 0.0]);
        assert_eq!(&lights[2..], &[[0.0; 4]; 2]);
    }

    #[test]
    fn effectors_feed_only_slots_that_select_owner_lights() {
        let lights = test_instance(2, 3).owner_point_lights();
        assert_eq!(&lights[..2], &[[0.0; 4]; 2]);
        assert_eq!(lights[2], [7.0, 6.8, 2.0, 0.0]);
    }
}

impl OwnerLights {
    pub(crate) fn new(file: &AvfxFile) -> Self {
        let slots = ["PL1S", "PL2S"].map(|tag| raw_int(file.root(), tag) == Some(3));
        let effectors = if slots.contains(&true) {
            file.effectors.iter().map(PointLight::new).collect()
        } else {
            Vec::new()
        };
        Self { slots, effectors }
    }

    pub(crate) fn gather(&self, instance: &EffectInstance) -> [[f32; 4]; 4] {
        let mut out = [[0.0; 4]; 4];
        if instance.queued || self.effectors.is_empty() {
            return out;
        }
        let origin = instance.params.host.xform(instance.root.origin);
        let mut nearest: [Option<(f32, u64, Sample)>; 2] = [None; 2];
        for slot in instance.slots.iter().flatten().filter(|slot| !slot.queued) {
            let Node::Emitter(emitter) = &slot.node else {
                continue;
            };
            if emitter.t > emitter.life || !emitter.ran {
                continue;
            }
            let index = instance.def.file.emitters[emitter.def].effector_index;
            let Some(Some(effector)) = self.effectors.get(index as usize) else {
                continue;
            };
            let mut fade = emitter.fade;
            let mut ancestor = slot.parent;
            while let Some(parent) = ancestor.and_then(|id| instance.slots[id].as_ref()) {
                if parent.queued {
                    fade = 0.0;
                    break;
                }
                if let Node::Emitter(emitter) = &parent.node {
                    fade *= emitter.fade;
                }
                ancestor = parent.parent;
            }
            let scale = emitter.s.x.max(emitter.s.y).max(emitter.s.z);
            let parent = instance.node_world(slot.top).mul(&emitter.m);
            let Some(sample) =
                effector.sample(emitter.t, emitter.life, &parent, fade * f64::from(scale))
            else {
                continue;
            };
            let key = sample.position.dot(origin).sqrt() - sample.reach;
            let key = if key.is_nan() { f32::INFINITY } else { key };
            let entry = Some((key, slot.serial, sample));
            let ahead = |other: &Option<(f32, u64, Sample)>| {
                other
                    .as_ref()
                    .is_none_or(|(rank, serial, _)| (key, slot.serial) < (*rank, *serial))
            };
            if ahead(&nearest[0]) {
                nearest[1] = nearest[0];
                nearest[0] = entry;
            } else if ahead(&nearest[1]) {
                nearest[1] = entry;
            }
        }
        let mut samples = nearest.into_iter().flatten().map(|(_, _, sample)| sample);
        for (enabled, pair) in self.slots.into_iter().zip(out.chunks_exact_mut(2)) {
            if !enabled {
                continue;
            }
            if let Some(sample) = samples.next() {
                let [x, y, z] = sample.position.to_arr();
                let [r, g, b] = sample.color;
                pair[0] = [x, y, z, 0.0];
                pair[1] = [r, g, b, sample.reach];
            }
        }
        out
    }
}
