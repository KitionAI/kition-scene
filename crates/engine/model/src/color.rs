//! Colour management for final renders: exposure, a view transform, and a look, turning the
//! scene-linear light a render keeps into display-linear values between 0 and 1, which are then
//! encoded as sRGB (the Color Management settings: View Transform, Look, Exposure).
//!
//! - **Standard** clips at white. With no look and no
//!   exposure it is exactly what renders did before colour management existed.
//! - **AgX** rolls highlights off towards white and desaturates them, after Troy Sobotka's AgX,
//!   in the form Eary Chow gave it: the light is taken to Rec. 2020 with its primaries drawn in
//!   and turned a little, each channel goes through a sigmoid over the stops from ten below middle
//!   grey to six and a half above, the hue is put back part of the way to what it was before
//!   the sigmoid, and the primaries are drawn out again. A colour the display cannot show is
//!   lifted into its range at the brightness it had. The matrices are the ones Filament
//!   publishes (google/filament, `ToneMapper.cpp`, Apache-2.0); the sigmoid's parameters are those
//!   of AgX_LUT_Gen.
//! - **Raw** shows the numbers of the light themselves, not encoded, clipped at white: for a picture
//!   that is data, or that something else forms.
//! - **Khronos PBR Neutral** is the Khronos Group's published tone mapper (KhronosGroup/
//!   ToneMapping, Apache-2.0): colours below 0.76 pass through unchanged and highlights compress
//!   towards white.
//!
//! Punchy (Wrensch's ASC CDL: power 1.35, saturation 1.4) and Greyscale act on the display-encoded
//! picture (a 2.2 power). So do the contrasts, about the encoded middle grey; but with AgX they
//! act on the light before its sigmoid: every channel's stops from middle grey are scaled, so
//! shadows and highlights still roll off, and a little saturation makes up for what the scaling
//! does to it.

use serde::{Deserialize, Serialize};

/// How scene light becomes display light.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ViewTransform {
    /// Clipped at white.
    #[default]
    Standard,
    /// Highlights roll off towards white.
    Agx,
    /// The Khronos PBR Neutral curve.
    KhronosPbrNeutral,
    /// The numbers of the light as they are, clipped at white: a picture that is not encoded.
    Raw,
}

impl ViewTransform {
    pub const NAMES: [&'static str; 4] = ["standard", "agx", "khronosPbrNeutral", "raw"];

    pub fn name(self) -> &'static str {
        match self {
            Self::Standard => "standard",
            Self::Agx => "agx",
            Self::KhronosPbrNeutral => "khronosPbrNeutral",
            Self::Raw => "raw",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "standard" => Some(Self::Standard),
            "agx" => Some(Self::Agx),
            "khronosPbrNeutral" => Some(Self::KhronosPbrNeutral),
            "raw" => Some(Self::Raw),
            _ => None,
        }
    }
}

/// A grade after the view transform.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Look {
    #[default]
    None,
    Punchy,
    Greyscale,
    VeryHighContrast,
    HighContrast,
    MediumHighContrast,
    MediumLowContrast,
    LowContrast,
    VeryLowContrast,
}

impl Look {
    pub const NAMES: [&'static str; 9] = [
        "none",
        "punchy",
        "greyscale",
        "veryHighContrast",
        "highContrast",
        "mediumHighContrast",
        "mediumLowContrast",
        "lowContrast",
        "veryLowContrast",
    ];

    /// The contrast of the encoded picture, that of the light's stops, and the saturation of
    /// those; `None` for a look that is no contrast.
    fn contrast(self) -> Option<(f32, f32, f32)> {
        match self {
            Self::None | Self::Punchy | Self::Greyscale => None,
            Self::VeryHighContrast => Some((1.5, 1.57, 0.9)),
            Self::HighContrast => Some((1.3, 1.4, 0.95)),
            Self::MediumHighContrast => Some((1.15, 1.2, 1.0)),
            Self::MediumLowContrast => Some((0.87, 0.9, 1.05)),
            Self::LowContrast => Some((0.75, 0.8, 1.1)),
            Self::VeryLowContrast => Some((0.62, 0.7, 1.15)),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Punchy => "punchy",
            Self::Greyscale => "greyscale",
            Self::VeryHighContrast => "veryHighContrast",
            Self::HighContrast => "highContrast",
            Self::MediumHighContrast => "mediumHighContrast",
            Self::MediumLowContrast => "mediumLowContrast",
            Self::LowContrast => "lowContrast",
            Self::VeryLowContrast => "veryLowContrast",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "none" => Some(Self::None),
            "punchy" => Some(Self::Punchy),
            "greyscale" => Some(Self::Greyscale),
            "veryHighContrast" => Some(Self::VeryHighContrast),
            "highContrast" => Some(Self::HighContrast),
            "mediumHighContrast" => Some(Self::MediumHighContrast),
            "mediumLowContrast" => Some(Self::MediumLowContrast),
            "lowContrast" => Some(Self::LowContrast),
            "veryLowContrast" => Some(Self::VeryLowContrast),
            _ => None,
        }
    }
}

/// A render's colour management.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ColorManagement {
    pub view: ViewTransform,
    pub look: Look,
    /// Stops: light is scaled by 2 to this power before the view transform.
    pub exposure: f32,
}

impl Default for ColorManagement {
    fn default() -> Self {
        Self { view: ViewTransform::Standard, look: Look::None, exposure: 0.0 }
    }
}

/// Rec. 709 luminance weights.
const LUMA: [f32; 3] = [0.2126, 0.7152, 0.0722];
/// The power the looks' display encoding uses.
const DISPLAY_GAMMA: f32 = 2.2;
/// Scene-linear middle grey, the contrast looks' pivot.
const MIDDLE_GREY: f32 = 0.18;

impl ColorManagement {
    /// The largest exposure either way, in stops.
    pub const MAX_EXPOSURE: f32 = 32.0;

    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// Whether this is plain clipping at white (Standard, no look, no exposure).
    pub fn is_standard(&self) -> bool {
        self.is_default()
    }

    /// Display-linear RGB, each between 0 and 1, for scene-linear `rgb`.
    pub fn apply(&self, rgb: [f32; 3]) -> [f32; 3] {
        let exposure = if self.exposure.is_finite() { self.exposure.clamp(-Self::MAX_EXPOSURE, Self::MAX_EXPOSURE) } else { 0.0 };
        let scale = exposure.exp2();
        let rgb = rgb.map(|value| if value.is_finite() { (value * scale).max(0.0) } else { 0.0 });
        let out = match self.view {
            ViewTransform::Standard => {
                let clipped = rgb.map(|value| value.min(1.0));
                if self.look == Look::None { clipped } else { self.graded(clipped) }
            }
            ViewTransform::KhronosPbrNeutral => {
                let mapped = khronos_pbr_neutral(rgb);
                if self.look == Look::None { mapped } else { self.graded(mapped) }
            }
            ViewTransform::Raw => {
                let decoded = rgb.map(shown_as);
                if self.look == Look::None { decoded } else { self.graded(decoded) }
            }
            ViewTransform::Agx => agx(rgb, self.look),
        };
        out.map(|value| if value.is_finite() { value.clamp(0.0, 1.0) } else { 0.0 })
    }

    /// Display-linear `rgb` through the look, by way of the display encoding.
    fn graded(&self, rgb: [f32; 3]) -> [f32; 3] {
        let encode = |value: f32| value.clamp(0.0, 1.0).powf(1.0 / DISPLAY_GAMMA);
        let pivot = encode(match self.view {
            ViewTransform::KhronosPbrNeutral => khronos_pbr_neutral([MIDDLE_GREY; 3])[0],
            ViewTransform::Raw => shown_as(MIDDLE_GREY),
            _ => MIDDLE_GREY,
        });
        look(self.look, rgb.map(encode), pivot).map(|value| value.max(0.0).powf(DISPLAY_GAMMA))
    }
}

/// The display light that an sRGB display shows for the number `value` in a picture.
fn shown_as(value: f32) -> f32 {
    let value = value.min(1.0);
    if value <= 0.040_45 { value / 12.92 } else { ((value + 0.055) / 1.055).powf(2.4) }
}

fn luma(rgb: [f32; 3]) -> f32 {
    rgb.iter().zip(LUMA).map(|(value, weight)| value * weight).sum()
}

/// A look applied to display-encoded `rgb`; `pivot` is middle grey's encoded value.
fn look(look: Look, rgb: [f32; 3], pivot: f32) -> [f32; 3] {
    if let Some((contrast, ..)) = look.contrast() {
        return rgb.map(|value| pivot + (value - pivot) * contrast);
    }
    match look {
        Look::Punchy => {
            let before = luma(rgb);
            rgb.map(|value| before + 1.4 * (value.max(0.0).powf(1.35) - before))
        }
        Look::Greyscale => [luma(rgb); 3],
        _ => rgb,
    }
}

/// Adapt each row to unit white so rounding in the matrices cannot tint the neutral axis.
fn mul(matrix: [[f32; 3]; 3], rgb: [f32; 3]) -> [f32; 3] {
    matrix.map(|row| row.iter().zip(rgb).map(|(weight, value)| weight * value).sum::<f32>() / row.iter().sum::<f32>())
}

/// Rec. 709 light to AgX's working primaries: Rec. 2020 drawn in towards white, so bright
/// saturated colours desaturate, and turned, so they keep their hue as they do.
const AGX_INSET: [[f32; 3]; 3] =
    [[0.544_814_75, 0.373_787_4, 0.081_397_86], [0.140_416_95, 0.754_137_6, 0.105_445_5], [0.088_810_42, 0.178_871_76, 0.732_317_8]];
/// The working primaries drawn out again after the curve, and back to Rec. 709.
const AGX_OUTSET: [[f32; 3]; 3] =
    [[1.964_887_4, -0.855_988_5, -0.108_898_92], [-0.299_313_37, 1.326_398, -0.027_084_6], [-0.164_352_74, -0.238_183_97, 1.402_536_7]];
/// The weights brightness is kept by when a colour is lifted into the display's range (the CIE
/// 2015 observer's, for Rec. 709 primaries).
const AGX_BRIGHTNESS: [f32; 3] = [0.206_773_8, 0.658_129_8, 0.135_096_42];
/// How much of the hue shift the per-channel curve makes is kept.
const AGX_HUE_SHIFT: f32 = 0.4;
// Parameters of the analytic AgX sigmoid, from Eary Chow's AgXBaseRec2020:
// https://github.com/EaryChow/AgX_LUT_Gen/blob/main/AgXBaseRec2020.py
const AGX_POWER: f32 = 2.4;

/// Display-linear light for scene light `rgb`, with the look `graded`.
fn agx(rgb: [f32; 3], graded: Look) -> [f32; 3] {
    let mut inset = mul(AGX_INSET, rgb);
    let contrast = graded.contrast();
    if let Some((_, contrast, saturation)) = contrast {
        // Nothing is so dark that it has no stops.
        let stops = inset.map(|value| (value.max(1e-10) / MIDDLE_GREY).log2() * contrast);
        let grey = luma(stops);
        inset = stops.map(|value| MIDDLE_GREY * (grey + saturation * (value - grey)).clamp(-64.0, 64.0).exp2());
    }
    let curved = inset.map(|value| agx_curve(value).powf(AGX_POWER));
    let [before, ..] = hsv(inset);
    let [after, saturation, value] = hsv(curved);
    // The way round the colour circle is the shorter one.
    let shift = after - before;
    let formed = from_hsv([before + AGX_HUE_SHIFT * (shift - shift.round()), saturation, value]);
    let shown = into_range(mul(AGX_OUTSET, formed));
    if graded == Look::None || contrast.is_some() {
        return shown;
    }
    let encoded = shown.map(|value| value.clamp(0.0, 1.0).powf(1.0 / AGX_POWER));
    look(graded, encoded, MIDDLE_GREY.powf(1.0 / AGX_POWER)).map(|value| value.max(0.0).powf(AGX_POWER))
}

/// The AgX sigmoid, from light to encoded light: the signed distance from middle grey in stops,
/// compressed. Both halves have the same slope at the pivot. The denominator bounds each half
/// exactly at its endpoint (black or white) without fitting a polynomial through the shadows.
fn agx_curve(value: f32) -> f32 {
    const TOE: f32 = 10.;
    const SHOULDER: f32 = 6.5;
    let pivot = MIDDLE_GREY.powf(1. / AGX_POWER);
    let power = |x: f32| x * x.sqrt();
    let stops = (value / MIDDLE_GREY).log2().clamp(-TOE, SHOULDER);
    let (span, headroom) = if stops < 0. { (TOE, pivot) } else { (SHOULDER, 1. - pivot) };
    let rise = stops * (AGX_POWER / (TOE + SHOULDER));
    let compression = power(rise.abs() / headroom) - power(stops.abs() / span);
    (pivot + rise / (1. + compression).powf(2. / 3.)).max(0.)
}

/// A colour with a channel below zero (one the display's primaries cannot make) lifted until none
/// is, and dimmed so it looks as bright as it did.
fn into_range(rgb: [f32; 3]) -> [f32; 3] {
    let [r, g, b] = rgb;
    let lowest = r.min(g).min(b);
    if lowest >= 0.0 {
        return rgb;
    }
    // Brightness here counts what the colour lacks of its own peak as well, so that a colour with
    // a negative brightness still has one to keep.
    let brightness = |[r, g, b]: [f32; 3]| {
        let weigh = |rgb: [f32; 3]| rgb.iter().zip(AGX_BRIGHTNESS).map(|(value, weight)| value * weight).sum::<f32>();
        let peak = r.max(g).max(b);
        weigh([r, g, b]) + (peak - r.min(g).min(b)) - weigh([peak - r, peak - g, peak - b])
    };
    let lifted = rgb.map(|value| value - lowest);
    let (before, after) = (brightness(rgb), brightness(lifted));
    let scale = if after > before && after > 0.0 { (before / after).max(0.0) } else { 1.0 };
    lifted.map(|value| value * scale)
}

/// Hue (in turns, 0 for a grey), saturation, and value.
fn hsv([r, g, b]: [f32; 3]) -> [f32; 3] {
    let peak = r.max(g).max(b);
    let range = peak - r.min(g).min(b);
    if range <= 0.0 || peak <= 0.0 {
        return [0.0, 0.0, peak];
    }
    let sixths = if peak == r {
        (g - b) / range
    } else if peak == g {
        (b - r) / range + 2.0
    } else {
        (r - g) / range + 4.0
    };
    [(sixths / 6.0).rem_euclid(1.0), range / peak, peak]
}

fn from_hsv([hue, saturation, value]: [f32; 3]) -> [f32; 3] {
    [5.0, 3.0, 1.0].map(|offset| {
        let k = (offset + hue * 6.0).rem_euclid(6.0);
        value - value * saturation * k.min(4.0 - k).clamp(0.0, 1.0)
    })
}

/// The Khronos PBR Neutral tone mapper.
fn khronos_pbr_neutral(rgb: [f32; 3]) -> [f32; 3] {
    const START_COMPRESSION: f32 = 0.8 - 0.04;
    const DESATURATION: f32 = 0.15;
    let lowest = rgb[0].min(rgb[1]).min(rgb[2]);
    let offset = if lowest < 0.08 { lowest - 6.25 * lowest * lowest } else { 0.04 };
    let rgb = rgb.map(|value| value - offset);
    let peak = rgb[0].max(rgb[1]).max(rgb[2]);
    if peak < START_COMPRESSION {
        return rgb;
    }
    let d = 1.0 - START_COMPRESSION;
    let new_peak = 1.0 - d * d / (peak + d - START_COMPRESSION);
    let scaled = rgb.map(|value| value * new_peak / peak);
    let g = 1.0 - 1.0 / (DESATURATION * (peak - new_peak) + 1.0);
    scaled.map(|value| value + (new_peak - value) * g)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: [f32; 3], b: [f32; 3], tolerance: f32) -> bool {
        a.iter().zip(b).all(|(a, b)| (a - b).abs() <= tolerance)
    }

    #[test]
    fn standard_without_exposure_clips_at_white() {
        let standard = ColorManagement::default();
        assert!(standard.is_standard());
        assert_eq!(standard.apply([0.25, 1.0, 3.0]), [0.25, 1.0, 1.0]);
        assert_eq!(standard.apply([-1.0, f32::NAN, f32::INFINITY]), [0.0, 0.0, 0.0]);
    }

    #[test]
    fn exposure_is_in_stops() {
        let brighter = ColorManagement { exposure: 1.0, ..ColorManagement::default() };
        assert_eq!(brighter.apply([0.25, 0.1, 0.6]), [0.5, 0.2, 1.0]);
        let darker = ColorManagement { exposure: -2.0, ..ColorManagement::default() };
        assert_eq!(darker.apply([1.0, 2.0, 8.0]), [0.25, 0.5, 1.0]);
    }

    #[test]
    fn agx_rolls_highlights_off_without_clipping() {
        let agx = ColorManagement { view: ViewTransform::Agx, ..ColorManagement::default() };
        let grey = agx.apply([0.18; 3]);
        // Middle grey lands near the middle of the display (about 0.2 linear, 0.48 encoded).
        assert!(grey[0] > 0.12 && grey[0] < 0.3, "{grey:?}");
        // Brighter light stays brighter all the way up: 1, 4, and 16 are told apart.
        let steps: Vec<f32> = [1.0, 4.0, 16.0].iter().map(|value| agx.apply([*value; 3])[1]).collect();
        assert!(steps.windows(2).all(|pair| pair[0] < pair[1]) && steps[2] <= 1.0, "{steps:?}");
        // A bright saturated red goes towards white rather than clipping to pure red.
        let red = agx.apply([8.0, 0.2, 0.2]);
        assert!(red[1] > 0.2 && red[0] > red[1], "{red:?}");
    }

    #[test]
    fn agx_forms_the_colours_its_reference_table_does() {
        // Encoded for an sRGB display, from the AgX base table for Rec. 709 displays.
        let table: [([f32; 3], [f32; 3]); 9] = [
            ([0.18, 0.18, 0.18], [0.4613, 0.4613, 0.4614]),
            ([1.0, 1.0, 1.0], [0.7710, 0.7710, 0.7710]),
            ([0.86, 0.47, 0.045], [0.7742, 0.6279, 0.3603]),
            ([6.0, 2.1, 0.48], [0.9700, 0.8446, 0.7633]),
            ([0.05, 0.6, 0.1], [0.3933, 0.6897, 0.3910]),
            ([8.0, 0.2, 0.2], [1.0, 0.7425, 0.7144]),
            ([0.01, 0.004, 0.02], [0.0690, 0.0398, 0.1231]),
            ([0.0, 1.0, 0.0], [0.4325, 0.7726, 0.3184]),
            ([0.0, 0.0, 4.0], [0.5187, 0.6193, 0.9711]),
        ];
        let settings = ColorManagement { view: ViewTransform::Agx, ..ColorManagement::default() };
        let encode = |value: f32| if value <= 0.003_130_8 { value * 12.92 } else { 1.055 * value.powf(1.0 / 2.4) - 0.055 };
        for (light, shown) in table {
            let formed = settings.apply(light).map(encode);
            assert!(near(formed, shown, 0.012), "{light:?}: {formed:?} against {shown:?}");
        }
    }

    #[test]
    fn khronos_neutral_keeps_low_values_and_compresses_highlights() {
        let neutral = ColorManagement { view: ViewTransform::KhronosPbrNeutral, ..ColorManagement::default() };
        // Above 0.08 every channel is offset by 0.04 and nothing else happens below 0.76.
        assert!(near(neutral.apply([0.5, 0.3, 0.2]), [0.46, 0.26, 0.16], 1e-6));
        let white = neutral.apply([10.0; 3]);
        assert!(white[0] > 0.97 && white[0] <= 1.0, "{white:?}");
    }

    #[test]
    fn raw_keeps_the_numbers_of_the_light() {
        let raw = ColorManagement { view: ViewTransform::Raw, ..ColorManagement::default() };
        let encode = |value: f32| if value <= 0.003_130_8 { value * 12.92 } else { 1.055 * value.powf(1.0 / 2.4) - 0.055 };
        assert!(near(raw.apply([0.02, 0.18, 0.7]).map(encode), [0.02, 0.18, 0.7], 1e-5));
        assert!(near(raw.apply([1.0, 5.0, -1.0]), [1.0, 1.0, 0.0], 1e-6));
        // Its exposure is that of the light, and a contrast turns about middle grey.
        let brighter = ColorManagement { exposure: 1.0, ..raw };
        assert!(near(brighter.apply([0.1; 3]).map(encode), [0.2; 3], 1e-5));
        let contrast = ColorManagement { look: Look::HighContrast, ..raw };
        assert!(near(contrast.apply([MIDDLE_GREY; 3]).map(encode), [MIDDLE_GREY; 3], 1e-4));
    }

    #[test]
    fn contrast_scales_the_stops_of_the_light_before_the_agx_curve() {
        let plain = ColorManagement { view: ViewTransform::Agx, ..ColorManagement::default() };
        for (look, contrast) in [(Look::VeryHighContrast, 1.57), (Look::MediumHighContrast, 1.2), (Look::LowContrast, 0.8)] {
            let graded = ColorManagement { look, ..plain };
            for stops in [-3.0f32, -1.0, 0.0, 1.0, 3.0] {
                let light = |stops: f32| [MIDDLE_GREY * stops.exp2(); 3];
                assert!(near(graded.apply(light(stops)), plain.apply(light(stops * contrast)), 1e-4), "{look:?} at {stops}");
            }
            // Black stays black, and what is far too bright white.
            assert!(graded.apply([0.0; 3])[0] < 1e-3 && graded.apply([1e6; 3])[1] > 0.99, "{look:?}");
        }
    }

    #[test]
    fn looks_grade_the_display_picture() {
        let grey = ColorManagement { look: Look::Greyscale, ..ColorManagement::default() };
        let out = grey.apply([0.8, 0.1, 0.1]);
        assert!(out[0] == out[1] && out[1] == out[2]);
        let high = ColorManagement { look: Look::HighContrast, ..ColorManagement::default() };
        let low = ColorManagement { look: Look::LowContrast, ..ColorManagement::default() };
        let (dark, bright) = ([0.03; 3], [0.7; 3]);
        assert!(high.apply(dark)[0] < low.apply(dark)[0] && high.apply(bright)[0] > low.apply(bright)[0]);
        // Middle grey is the pivot.
        assert!(near(high.apply([0.18; 3]), [0.18; 3], 1e-4));
        let punchy = ColorManagement { view: ViewTransform::Agx, look: Look::Punchy, ..ColorManagement::default() };
        let plain = ColorManagement { view: ViewTransform::Agx, ..ColorManagement::default() };
        let (a, b) = (punchy.apply([0.6, 0.1, 0.05]), plain.apply([0.6, 0.1, 0.05]));
        assert!(a[0] - a[2] > b[0] - b[2], "punchy is more saturated: {a:?} {b:?}");
    }

    #[test]
    fn settings_save_by_name() {
        let settings = ColorManagement { view: ViewTransform::KhronosPbrNeutral, look: Look::HighContrast, exposure: 0.5 };
        let text = serde_json::to_string(&settings).unwrap_or_default();
        assert_eq!(text, r#"{"view":"khronosPbrNeutral","look":"highContrast","exposure":0.5}"#);
        for name in ViewTransform::NAMES {
            assert_eq!(ViewTransform::from_name(name).map(ViewTransform::name), Some(name));
        }
        for name in Look::NAMES {
            assert_eq!(Look::from_name(name).map(Look::name), Some(name));
        }
    }
}
