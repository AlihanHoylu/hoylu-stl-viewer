//! Production parameters, read from a versioned JSON file. The code holds no
//! default for any of them: every number comes from a profile, which states
//! where its numbers come from and whether test prints have confirmed them.
//! [`Profile::validate`] only rejects values that make no physical sense.

use serde::{Deserialize, Serialize};

/// The profile format this build reads.
pub const SCHEMA: u32 = 1;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    pub schema: u32,
    pub name: String,
    pub provenance: Provenance,
    pub printer: Printer,
    pub resin: Resin,
    pub analysis: Analysis,
    pub supports: Supports,
    pub placement: Placement,
    pub surfaces: Surfaces,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Provenance {
    /// Where the numbers come from.
    pub source: String,
    /// False until test prints have confirmed the numbers.
    pub calibrated: bool,
    #[serde(default)]
    pub notes: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Printer {
    /// Pixel size in X and Y, µm.
    pub pixel_um: [f32; 2],
    /// Layer thickness, µm.
    pub layer_um: f32,
    /// Build volume X, Y, Z, mm.
    pub plate_mm: [f32; 3],
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Resin {
    /// How far a layer may reach beyond the one below it without support, mm.
    pub self_support_mm: f32,
    /// Minimum ratio of the supports' total tip area to the largest layer area
    /// they carry. `null` until calibrated: the load check then only reports.
    pub contact_area_ratio: Option<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Connectivity {
    Four,
    Eight,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Analysis {
    /// Analysis pixels per printer pixel along each axis (1 = printer resolution).
    pub supersample: u32,
    pub connectivity: Connectivity,
    /// A region rests on the layer below when it overlaps it by at least this
    /// many pixels, or by `island_overlap_ratio` of its own area if that is less.
    pub island_min_pixels: u32,
    pub island_overlap_ratio: f32,
    /// Regions of fewer pixels are noise and ignored.
    pub min_region_pixels: u32,
    /// Surfaces steeper than this from vertical overhang; 0° is a vertical wall.
    pub critical_angle_deg: f32,
    /// A vertex is a local minimum when nothing within this distance is lower, mm.
    pub local_minimum_radius_mm: f32,
    /// An island smaller than this, mm², that joins a supported region within
    /// `absorb_island_layers` layers needs no support: the following exposures
    /// cure it into that region. 0 supports every island.
    pub absorb_island_area_mm2: f32,
    pub absorb_island_layers: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Supports {
    pub tip_diameter: f32,
    /// How deep the tip reaches into the model, mm.
    pub penetration: f32,
    pub neck: Section,
    pub head: Section,
    pub shaft_diameter: f32,
    /// Largest lean of a shaft from vertical, degrees.
    pub max_tilt_deg: f32,
    pub base: Base,
    /// A slab under all bases; `null` lets every base stand on the plate.
    pub raft: Option<Raft>,
    /// Gap between the plate and the lowest point of the model, mm.
    pub elevation: f32,
    /// Sides of every round strut.
    pub segments: u32,
    /// Smallest gap between a shaft or base and the model, mm.
    pub safety_distance: f32,
    /// Smallest gap between a head and the model, mm. Heads sit next to the
    /// tip, among fine detail, so this is usually far smaller.
    pub head_safety_distance: f32,
    /// Whether a strut may end on the model instead of the raft (leaves a mark).
    pub allow_model_anchor: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Section {
    pub diameter: f32,
    pub length: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Base {
    pub diameter: f32,
    pub height: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Raft {
    pub thickness: f32,
    /// How far the raft reaches past the outermost strut base, mm.
    pub margin: f32,
    pub chamfer_deg: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Placement {
    /// Distance a support reaches on the layers above it: pairs of
    /// (height above the support, radius), mm, heights ascending.
    pub influence_curve: Vec<[f32; 2]>,
    /// Spacing of samples along the outline that a layer adds over the one below, mm.
    pub overhang_sample_mm: f32,
    pub weights: Weights,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Weights {
    pub volume: f32,
    pub count: f32,
    pub surface: f32,
    pub removal: f32,
    pub symmetry: f32,
    pub footprint: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Surfaces {
    pub ring_inner: SurfaceRule,
    pub ring_outer: SurfaceRule,
    pub ring_side: SurfaceRule,
    pub ring_head: SurfaceRule,
    pub generic: SurfaceRule,
    pub thin: ThinRule,
    /// Outward reach of a ring's head (setting) beyond the band that marks it, mm.
    pub ring_head_margin_mm: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SurfaceRule {
    pub allowed: bool,
    #[serde(default)]
    pub penalty: f32,
    /// Overrides `supports.tip_diameter` on this surface.
    #[serde(default)]
    pub tip_diameter: Option<f32>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ThinRule {
    /// Walls thinner than this count as thin, mm.
    pub below_mm: f32,
    pub allowed: bool,
    #[serde(default)]
    pub penalty: f32,
}

/// A profile that cannot be used, with the reason in Turkish for the operator.
#[derive(Debug, Clone, PartialEq)]
pub struct ProfileError(pub String);

impl std::fmt::Display for ProfileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ProfileError {}

impl Profile {
    pub fn from_json(text: &str) -> Result<Profile, ProfileError> {
        let profile: Profile =
            serde_json::from_str(text).map_err(|e| ProfileError(format!("Profil okunamadı: {e}")))?;
        profile.validate()?;
        Ok(profile)
    }

    pub fn load(path: &std::path::Path) -> Result<Profile, ProfileError> {
        let text =
            std::fs::read_to_string(path).map_err(|e| ProfileError(format!("{} açılamadı: {e}", path.display())))?;
        Profile::from_json(&text)
    }

    /// Rejects values that make no physical sense. It does not judge whether
    /// a value is good for printing: that is what calibration is for.
    pub fn validate(&self) -> Result<(), ProfileError> {
        let fail = |field: &str, why: &str| Err(ProfileError(format!("Profilde {field}: {why}")));
        if self.schema != SCHEMA {
            return fail("schema", &format!("{} desteklenmiyor, bu sürüm {SCHEMA} okur", self.schema));
        }
        let positive = [
            ("printer.pixel_um[0]", self.printer.pixel_um[0]),
            ("printer.pixel_um[1]", self.printer.pixel_um[1]),
            ("printer.layer_um", self.printer.layer_um),
            ("printer.plate_mm[0]", self.printer.plate_mm[0]),
            ("printer.plate_mm[1]", self.printer.plate_mm[1]),
            ("printer.plate_mm[2]", self.printer.plate_mm[2]),
            ("resin.self_support_mm", self.resin.self_support_mm),
            ("analysis.local_minimum_radius_mm", self.analysis.local_minimum_radius_mm),
            ("supports.tip_diameter", self.supports.tip_diameter),
            ("supports.neck.diameter", self.supports.neck.diameter),
            ("supports.head.diameter", self.supports.head.diameter),
            ("supports.head.length", self.supports.head.length),
            ("supports.shaft_diameter", self.supports.shaft_diameter),
            ("supports.base.diameter", self.supports.base.diameter),
            ("supports.base.height", self.supports.base.height),
            ("supports.elevation", self.supports.elevation),
            ("placement.overhang_sample_mm", self.placement.overhang_sample_mm),
            ("surfaces.thin.below_mm", self.surfaces.thin.below_mm),
        ];
        for (field, value) in positive {
            if !(value.is_finite() && value > 0.0) {
                return fail(field, "sıfırdan büyük olmalı");
            }
        }
        let non_negative = [
            ("supports.penetration", self.supports.penetration),
            ("supports.neck.length", self.supports.neck.length),
            ("analysis.absorb_island_area_mm2", self.analysis.absorb_island_area_mm2),
            ("supports.safety_distance", self.supports.safety_distance),
            ("supports.head_safety_distance", self.supports.head_safety_distance),
            ("surfaces.ring_head_margin_mm", self.surfaces.ring_head_margin_mm),
        ];
        for (field, value) in non_negative {
            if !(value.is_finite() && value >= 0.0) {
                return fail(field, "negatif olamaz");
            }
        }
        if let Some(ratio) = self.resin.contact_area_ratio
            && !(ratio.is_finite() && ratio > 0.0)
        {
            return fail("resin.contact_area_ratio", "sıfırdan büyük ya da null olmalı");
        }
        let a = &self.analysis;
        if a.supersample == 0 || a.supersample > 8 {
            return fail("analysis.supersample", "1 ile 8 arasında olmalı");
        }
        if !(0.0..=1.0).contains(&a.island_overlap_ratio) {
            return fail("analysis.island_overlap_ratio", "0 ile 1 arasında olmalı");
        }
        if !(0.0..90.0).contains(&a.critical_angle_deg) {
            return fail("analysis.critical_angle_deg", "0 ile 90 derece arasında olmalı");
        }
        let s = &self.supports;
        if !(0.0..90.0).contains(&s.max_tilt_deg) {
            return fail("supports.max_tilt_deg", "0 ile 90 derece arasında olmalı");
        }
        if let Some(r) = &s.raft {
            if !(r.thickness.is_finite() && r.thickness > 0.0) {
                return fail("supports.raft.thickness", "sıfırdan büyük olmalı");
            }
            if !(r.margin.is_finite() && r.margin >= 0.0) {
                return fail("supports.raft.margin", "negatif olamaz");
            }
            if !(0.0..90.0).contains(&r.chamfer_deg) {
                return fail("supports.raft.chamfer_deg", "0 ile 90 derece arasında olmalı");
            }
        }
        if s.neck.diameter > s.head.diameter || s.head.diameter > s.shaft_diameter * 1.0001 {
            return fail("supports", "boyun ≤ baş ≤ gövde çapı olmalı");
        }
        if s.shaft_diameter > s.base.diameter {
            return fail("supports.base.diameter", "gövde çapından küçük olamaz");
        }
        if s.segments < 3 {
            return fail("supports.segments", "en az 3 olmalı");
        }
        let curve = &self.placement.influence_curve;
        if curve.is_empty() {
            return fail("placement.influence_curve", "en az bir nokta gerekli");
        }
        if curve[0][0] != 0.0 {
            return fail("placement.influence_curve", "ilk nokta 0 yükseklikte olmalı");
        }
        if curve.iter().any(|p| !(p[1].is_finite() && p[1] > 0.0)) {
            return fail("placement.influence_curve", "yarıçaplar sıfırdan büyük olmalı");
        }
        if curve.windows(2).any(|w| w[1][0] <= w[0][0]) {
            return fail("placement.influence_curve", "yükseklikler artan sırada olmalı");
        }
        let w = &self.placement.weights;
        if [w.volume, w.count, w.surface, w.removal, w.symmetry, w.footprint]
            .iter()
            .any(|v| !(v.is_finite() && *v >= 0.0))
        {
            return fail("placement.weights", "ağırlıklar negatif olamaz");
        }
        let surfaces = [
            ("ring_inner", &self.surfaces.ring_inner),
            ("ring_outer", &self.surfaces.ring_outer),
            ("ring_side", &self.surfaces.ring_side),
            ("ring_head", &self.surfaces.ring_head),
            ("generic", &self.surfaces.generic),
        ];
        for (name, rule) in surfaces {
            if !(rule.penalty.is_finite() && rule.penalty >= 0.0) {
                return fail(&format!("surfaces.{name}.penalty"), "negatif olamaz");
            }
            if rule.tip_diameter.is_some_and(|d| !(d.is_finite() && d > 0.0)) {
                return fail(&format!("surfaces.{name}.tip_diameter"), "sıfırdan büyük olmalı");
            }
        }
        Ok(())
    }

    /// Radius a support reaches `height` mm above itself: the influence curve,
    /// linear between its points and flat past the last one.
    pub fn influence(&self, height: f32) -> f32 {
        let curve = &self.placement.influence_curve;
        let height = height.max(0.0);
        match curve.iter().position(|p| p[0] > height) {
            None => curve.last().map_or(0.0, |p| p[1]),
            Some(0) => curve[0][1],
            Some(i) => {
                let (a, b) = (curve[i - 1], curve[i]);
                a[1] + (b[1] - a[1]) * (height - a[0]) / (b[0] - a[0])
            }
        }
    }

    /// Analysis pixel size, mm.
    pub fn analysis_pitch(&self) -> [f32; 2] {
        let s = self.analysis.supersample as f32;
        [self.printer.pixel_um[0] / 1000.0 / s, self.printer.pixel_um[1] / 1000.0 / s]
    }

    pub fn layer_mm(&self) -> f32 {
        self.printer.layer_um / 1000.0
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// The starting profile shipped in the repository.
    pub(crate) fn starting() -> Profile {
        Profile::from_json(include_str!("../../../profiles/yuzuk-baslangic.json")).expect("starting profile")
    }

    #[test]
    fn starting_profile_is_valid_and_marked_uncalibrated() {
        let p = starting();
        assert!(!p.provenance.calibrated);
        assert!(p.resin.contact_area_ratio.is_none());
    }

    #[test]
    fn nonsense_values_are_rejected_with_the_field() {
        let mut p = starting();
        p.supports.tip_diameter = 0.0;
        assert!(p.validate().unwrap_err().0.contains("supports.tip_diameter"));
        let mut p = starting();
        p.placement.influence_curve = vec![[0.0, 3.0], [2.0, 4.0], [1.0, 5.0]];
        assert!(p.validate().unwrap_err().0.contains("artan"));
        let mut p = starting();
        p.supports.neck.diameter = p.supports.head.diameter * 2.0;
        assert!(p.validate().is_err());
        let text = include_str!("../../../profiles/yuzuk-baslangic.json").replace("\"schema\": 1", "\"schema\": 9");
        assert!(Profile::from_json(&text).unwrap_err().0.contains("schema"));
        let unknown = include_str!("../../../profiles/yuzuk-baslangic.json").replacen('{', "{\"typo\": 1, ", 1);
        assert!(Profile::from_json(&unknown).is_err(), "unknown fields are refused");
    }

    #[test]
    fn influence_is_linear_between_points_and_flat_after() {
        let mut p = starting();
        p.placement.influence_curve = vec![[0.0, 2.0], [10.0, 4.0]];
        assert_eq!(p.influence(0.0), 2.0);
        assert_eq!(p.influence(5.0), 3.0);
        assert_eq!(p.influence(50.0), 4.0);
        assert_eq!(p.influence(-1.0), 2.0);
    }
}
