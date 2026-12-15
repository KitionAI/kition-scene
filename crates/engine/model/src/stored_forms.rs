//! How small fixed groups of values are written (stored, read and taken by commands): a group whose
//! order is only a convention (per-axis flags, a range's two ends, a matrix's columns) is an object
//! with named members, and a colour is kition-sdk's `kdm.Color` with the `rgbFloat` base. A point
//! or a vector keeps `[x, y, z]`. Each module here is a `#[serde(with = ...)]` form for a field the
//! engine holds as an array.

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// Per-axis flags (`[bool; 3]`) as `{"x": …, "y": …, "z": …}`.
pub mod axes {
    use super::*;

    #[derive(Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Axes {
        x: bool,
        y: bool,
        z: bool,
    }

    pub fn serialize<S: Serializer>(value: &[bool; 3], serializer: S) -> Result<S::Ok, S::Error> {
        let [x, y, z] = *value;
        Axes { x, y, z }.serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<[bool; 3], D::Error> {
        let Axes { x, y, z } = Axes::deserialize(deserializer)?;
        Ok([x, y, z])
    }
}

/// A range's lower and upper ends (`[f32; 2]`) as `{"min": …, "max": …}`.
pub mod range {
    use super::*;

    #[derive(Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub(super) struct Range {
        pub(super) min: f32,
        pub(super) max: f32,
    }

    pub fn serialize<S: Serializer>(value: &[f32; 2], serializer: S) -> Result<S::Ok, S::Error> {
        let [min, max] = *value;
        Range { min, max }.serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<[f32; 2], D::Error> {
        let Range { min, max } = Range::deserialize(deserializer)?;
        Ok([min, max])
    }
}

/// An optional range ([`range`]); `None` is `null`.
pub mod optional_range {
    use super::range::Range;
    use super::*;

    pub fn serialize<S: Serializer>(value: &Option<[f32; 2]>, serializer: S) -> Result<S::Ok, S::Error> {
        value.map(|[min, max]| Range { min, max }).serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<[f32; 2]>, D::Error> {
        Ok(Option::<Range>::deserialize(deserializer)?.map(|Range { min, max }| [min, max]))
    }
}

/// Three optional ranges, X, Y and Z, each [`range`]'s form or `null`.
pub mod axis_ranges {
    use super::range::Range;
    use super::*;

    pub fn serialize<S: Serializer>(value: &[Option<[f32; 2]>; 3], serializer: S) -> Result<S::Ok, S::Error> {
        value.map(|slot| slot.map(|[min, max]| Range { min, max })).serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<[Option<[f32; 2]>; 3], D::Error> {
        let slots = <[Option<Range>; 3]>::deserialize(deserializer)?;
        Ok(slots.map(|slot| slot.map(|Range { min, max }| [min, max])))
    }
}

/// For each of the owner's axes, the axis it reads (`[u8; 3]`, 0 to 2) as
/// `{"x": "x" | "y" | "z", "y": …, "z": …}`.
pub mod axis_mapping {
    use super::*;

    #[derive(Clone, Copy, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    enum Axis {
        X,
        Y,
        Z,
    }

    impl Axis {
        fn of(index: u8) -> Self {
            match index {
                1 => Self::Y,
                2 => Self::Z,
                _ => Self::X,
            }
        }

        fn index(self) -> u8 {
            match self {
                Self::X => 0,
                Self::Y => 1,
                Self::Z => 2,
            }
        }
    }

    #[derive(Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Mapping {
        x: Axis,
        y: Axis,
        z: Axis,
    }

    pub fn serialize<S: Serializer>(value: &[u8; 3], serializer: S) -> Result<S::Ok, S::Error> {
        let [x, y, z] = value.map(Axis::of);
        Mapping { x, y, z }.serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<[u8; 3], D::Error> {
        let Mapping { x, y, z } = Mapping::deserialize(deserializer)?;
        Ok([x, y, z].map(Axis::index))
    }
}

/// A lattice's points along U, V and W (`[u32; 3]`) as `{"u": …, "v": …, "w": …}`.
pub mod uvw {
    use super::*;

    #[derive(Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Uvw {
        u: u32,
        v: u32,
        w: u32,
    }

    pub fn serialize<S: Serializer>(value: &[u32; 3], serializer: S) -> Result<S::Ok, S::Error> {
        let [u, v, w] = *value;
        Uvw { u, v, w }.serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<[u32; 3], D::Error> {
        let Uvw { u, v, w } = Uvw::deserialize(deserializer)?;
        Ok([u, v, w])
    }
}

/// An affine 4×4 matrix as its three axes and its translation, each `[x, y, z]`:
/// `{"xAxis", "yAxis", "zAxis", "translation"}` (the bottom row is always 0, 0, 0, 1).
pub mod matrix {
    use super::*;
    use glam::{Mat4, Vec3};

    #[derive(Serialize, Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    struct Affine {
        x_axis: Vec3,
        y_axis: Vec3,
        z_axis: Vec3,
        translation: Vec3,
    }

    pub fn serialize<S: Serializer>(value: &Mat4, serializer: S) -> Result<S::Ok, S::Error> {
        Affine {
            x_axis: value.x_axis.truncate(),
            y_axis: value.y_axis.truncate(),
            z_axis: value.z_axis.truncate(),
            translation: value.w_axis.truncate(),
        }
        .serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Mat4, D::Error> {
        let Affine { x_axis, y_axis, z_axis, translation } = Affine::deserialize(deserializer)?;
        Ok(Mat4::from_cols(x_axis.extend(0.0), y_axis.extend(0.0), z_axis.extend(0.0), translation.extend(1.0)))
    }
}

/// An opaque linear colour (`Vec3` or `[f32; 3]`) as `kdm.Color` `{"rgbFloat": [r, g, b]}`.
pub mod rgb {
    use super::*;

    #[derive(Serialize, Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    struct Rgb {
        rgb_float: [f32; 3],
    }

    pub fn serialize<S: Serializer, C: Copy + Into<[f32; 3]>>(value: &C, serializer: S) -> Result<S::Ok, S::Error> {
        Rgb { rgb_float: (*value).into() }.serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>, C: From<[f32; 3]>>(deserializer: D) -> Result<C, D::Error> {
        Ok(C::from(Rgb::deserialize(deserializer)?.rgb_float))
    }
}

/// A linear colour with its alpha (`[f32; 4]`) as `kdm.Color` `{"rgbFloat": [r, g, b], "alpha": a}`,
/// `alpha` left out when it is 1.
pub mod rgba {
    use super::*;

    fn is_opaque(alpha: &f32) -> bool {
        *alpha == 1.0
    }

    fn opaque() -> f32 {
        1.0
    }

    #[derive(Serialize, Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    struct Rgba {
        rgb_float: [f32; 3],
        #[serde(default = "opaque", skip_serializing_if = "is_opaque")]
        alpha: f32,
    }

    pub fn serialize<S: Serializer>(value: &[f32; 4], serializer: S) -> Result<S::Ok, S::Error> {
        let [r, g, b, alpha] = *value;
        Rgba { rgb_float: [r, g, b], alpha }.serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<[f32; 4], D::Error> {
        let Rgba { rgb_float: [r, g, b], alpha } = Rgba::deserialize(deserializer)?;
        Ok([r, g, b, alpha])
    }
}

#[cfg(test)]
mod tests {
    use glam::{Mat4, Quat, Vec3};
    use serde::{Deserialize, Serialize};
    use serde_json::json;

    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct Forms {
        #[serde(with = "super::axes")]
        axes: [bool; 3],
        #[serde(with = "super::range")]
        range: [f32; 2],
        #[serde(with = "super::optional_range")]
        none: Option<[f32; 2]>,
        #[serde(with = "super::axis_ranges")]
        per_axis: [Option<[f32; 2]>; 3],
        #[serde(with = "super::axis_mapping")]
        mapping: [u8; 3],
        #[serde(with = "super::uvw")]
        resolution: [u32; 3],
        #[serde(with = "super::matrix")]
        matrix: Mat4,
        #[serde(with = "super::rgb")]
        light: Vec3,
        #[serde(with = "super::rgba")]
        base: [f32; 4],
        #[serde(with = "super::rgba")]
        clear: [f32; 4],
    }

    #[test]
    fn groups_are_named_members_and_read_back() {
        let matrix = Mat4::from_scale_rotation_translation(Vec3::new(1.0, 2.0, 0.5), Quat::from_rotation_z(0.5), Vec3::new(1.0, -2.0, 3.0));
        let forms = Forms {
            axes: [true, false, true],
            range: [-1.0, 2.0],
            none: None,
            per_axis: [Some([0.0, 0.5]), None, Some([-0.25, 0.25])],
            mapping: [2, 0, 1],
            resolution: [2, 3, 4],
            matrix,
            light: Vec3::new(4.0, 1.5, 0.25),
            base: [0.5, 0.25, 1.0, 1.0],
            clear: [0.5, 0.25, 1.0, 0.5],
        };
        let value = serde_json::to_value(&forms).unwrap();
        assert_eq!(value["axes"], json!({ "x": true, "y": false, "z": true }));
        assert_eq!(value["range"], json!({ "min": -1.0, "max": 2.0 }));
        assert_eq!(value["none"], json!(null));
        assert_eq!(value["per_axis"], json!([{ "min": 0.0, "max": 0.5 }, null, { "min": -0.25, "max": 0.25 }]));
        assert_eq!(value["mapping"], json!({ "x": "z", "y": "x", "z": "y" }));
        assert_eq!(value["resolution"], json!({ "u": 2, "v": 3, "w": 4 }));
        assert_eq!(value["matrix"]["translation"], json!([1.0, -2.0, 3.0]));
        assert_eq!(value["light"], json!({ "rgbFloat": [4.0, 1.5, 0.25] }));
        assert_eq!(value["base"], json!({ "rgbFloat": [0.5, 0.25, 1.0] }));
        assert_eq!(value["clear"], json!({ "rgbFloat": [0.5, 0.25, 1.0], "alpha": 0.5 }));
        let back: Forms = serde_json::from_value(value).unwrap();
        assert_eq!(back, forms);
    }

    #[test]
    fn a_tuple_or_an_unknown_member_is_refused() {
        assert!(serde_json::from_value::<Forms>(json!({ "axes": [true, false, true] })).is_err());
        #[derive(Debug, Deserialize)]
        #[allow(dead_code)]
        struct One {
            #[serde(with = "super::rgb")]
            color: Vec3,
        }
        assert!(serde_json::from_value::<One>(json!({ "color": [1.0, 0.0, 0.0] })).is_err());
        assert!(serde_json::from_value::<One>(json!({ "color": { "rgbFloat": [1.0, 0.0, 0.0], "theme": "accent1" } })).is_err());
        assert!(serde_json::from_value::<One>(json!({ "color": { "rgbFloat": [1.0, 0.0, 0.0] } })).is_ok());
    }
}
