//! Sentinel Digital Twin — Phase 0 Spatial Core PoC
//!
//! Validates four foundational guarantees in pure Rust (zero external dependencies):
//! 1. Exact, handedness-preserving Canonical Z-up (BIM/IFC/DB) <-> glTF Y-up transforms.
//! 2. Epistemic provenance invariants (measured / documented / inferred / unknown).
//! 3. Dimensional verification math comparing LiDAR/model spans against manual laser control spans.
//! 4. Spec-compliant binary glTF 2.0 (.glb) emission embedding `extras.sentinel_id` on nodes.

/// Right-handed Canonical House Frame: +X East, +Y North, +Z Up (meters).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CanonicalPoint {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

/// Right-handed glTF / Three.js Frame: +X Right, +Y Up, +Z South (meters).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GltfPoint {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

impl CanonicalPoint {
    pub const fn new(x: f64, y: f64, z: f64) -> Self {
        Self { x, y, z }
    }

    /// Pure -90 deg rotation around X axis (orthogonal, det = +1, preserves winding).
    pub fn to_gltf(self) -> GltfPoint {
        GltfPoint {
            x: self.x,
            y: self.z,
            z: -self.y,
        }
    }

    pub fn distance_mm(self, other: Self) -> f64 {
        let dx = self.x - other.x;
        let dy = self.y - other.y;
        let dz = self.z - other.z;
        (dx * dx + dy * dy + dz * dz).sqrt() * 1000.0
    }
}

impl GltfPoint {
    /// Exact inverse (+90 deg rotation around X axis).
    pub fn to_canonical(self) -> CanonicalPoint {
        CanonicalPoint {
            x: self.x,
            y: -self.z,
            z: self.y,
        }
    }
}

/// Epistemic provenance tier per docs/05-canonical-data-model.md.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VerificationTier {
    Measured,
    Documented,
    Inferred,
    Unknown,
}

impl VerificationTier {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Measured => "measured",
            Self::Documented => "documented",
            Self::Inferred => "inferred",
            Self::Unknown => "unknown",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Provenance {
    pub tier: VerificationTier,
    pub source_type: String,
    pub estimated_accuracy_mm: Option<f64>,
    pub confidence: f64,
}

impl Provenance {
    /// Enforces core honesty invariants so inferred/unknown elements cannot masquerade as verified truth.
    pub fn validate(&self) -> Result<(), String> {
        if !(0.0..=1.0).contains(&self.confidence) {
            return Err("confidence must be in [0.0, 1.0]".into());
        }
        match self.tier {
            VerificationTier::Unknown => {
                if self.estimated_accuracy_mm.is_some() {
                    return Err("unknown tier must not claim a numeric estimated_accuracy_mm".into());
                }
                if self.confidence > 0.25 {
                    return Err("unknown tier confidence must be <= 0.25".into());
                }
            }
            VerificationTier::Inferred => {
                if self.confidence > 0.75 {
                    return Err("inferred tier confidence must be <= 0.75".into());
                }
            }
            VerificationTier::Measured | VerificationTier::Documented => {
                match self.estimated_accuracy_mm {
                    Some(acc) if acc > 0.0 => {}
                    _ => return Err("measured/documented tiers require positive estimated_accuracy_mm".into()),
                }
            }
        }
        Ok(())
    }
}

/// Dimensional control span check per docs/06-coordinate-system-and-accuracy.md.
#[derive(Debug, Clone)]
pub struct SpanCheck {
    pub span_id: String,
    pub reference_mm: f64,
    pub model_mm: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QcGrade {
    Pass,
    Warn,
    Fail,
}

#[derive(Debug, Clone)]
pub struct SpanReport {
    pub span_id: String,
    pub signed_error_mm: f64,
    pub relative_error_pct: f64,
    pub grade: QcGrade,
}

#[derive(Debug, Clone)]
pub struct RoomQcSummary {
    pub rmse_mm: f64,
    pub max_abs_error_mm: f64,
    pub overall_grade: QcGrade,
    pub spans: Vec<SpanReport>,
}

pub fn evaluate_room_qc(checks: &[SpanCheck]) -> RoomQcSummary {
    assert!(!checks.is_empty(), "at least one control span is required");
    let mut spans = Vec::with_capacity(checks.len());
    let mut sq_sum = 0.0_f64;
    let mut max_abs = 0.0_f64;
    let mut overall = QcGrade::Pass;

    for c in checks {
        let err = c.model_mm - c.reference_mm;
        let abs_err = err.abs();
        let rel_pct = (abs_err / c.reference_mm.max(1e-6)) * 100.0;
        sq_sum += err * err;
        if abs_err > max_abs {
            max_abs = abs_err;
        }
        let grade = if abs_err <= 15.0 && rel_pct <= 0.5 {
            QcGrade::Pass
        } else if abs_err <= 30.0 {
            QcGrade::Warn
        } else {
            QcGrade::Fail
        };
        if grade == QcGrade::Fail {
            overall = QcGrade::Fail;
        } else if grade == QcGrade::Warn && overall == QcGrade::Pass {
            overall = QcGrade::Warn;
        }
        spans.push(SpanReport {
            span_id: c.span_id.clone(),
            signed_error_mm: err,
            relative_error_pct: rel_pct,
            grade,
        });
    }

    let rmse_mm = (sq_sum / (checks.len() as f64)).sqrt();
    if rmse_mm > 10.0 && overall == QcGrade::Pass {
        overall = QcGrade::Warn;
    }

    RoomQcSummary {
        rmse_mm,
        max_abs_error_mm: max_abs,
        overall_grade: overall,
        spans,
    }
}

/// Emit a minimal, spec-compliant binary glTF 2.0 (.glb) containing a synthetic calibration triangle
/// converted from Canonical Z-up to glTF Y-up, with embedded `extras.sentinel_id` metadata.
pub fn emit_calibration_glb(
    sentinel_id: &str,
    tier: VerificationTier,
    canon_verts: [CanonicalPoint; 3],
) -> Vec<u8> {
    let gltf_verts: [GltfPoint; 3] = [
        canon_verts[0].to_gltf(),
        canon_verts[1].to_gltf(),
        canon_verts[2].to_gltf(),
    ];

    let mut min_v = [f32::INFINITY; 3];
    let mut max_v = [f32::NEG_INFINITY; 3];
    let mut bin_bytes = Vec::with_capacity(36);
    for p in gltf_verts {
        let coords = [p.x as f32, p.y as f32, p.z as f32];
        for i in 0..3 {
            min_v[i] = min_v[i].min(coords[i]);
            max_v[i] = max_v[i].max(coords[i]);
            bin_bytes.extend_from_slice(&coords[i].to_le_bytes());
        }
    }
    // Pad BIN chunk to 4-byte boundary with 0x00
    while bin_bytes.len() % 4 != 0 {
        bin_bytes.push(0x00);
    }

    let json_str = format!(
        concat!(
            "{{\"asset\":{{\"version\":\"2.0\",\"generator\":\"sentinel-spatial-core-poc\"}},",
            "\"scene\":0,\"scenes\":[{{\"nodes\":[0]}}],",
            "\"nodes\":[{{\"name\":\"{id}\",\"mesh\":0,",
            "\"extras\":{{\"sentinel_id\":\"{id}\",\"verification_tier\":\"{tier}\",\"fixture\":\"synthetic_calibration\"}}}}],",
            "\"meshes\":[{{\"primitives\":[{{\"attributes\":{{\"POSITION\":0}}}}]}}],",
            "\"buffers\":[{{\"byteLength\":{bin_len}}}],",
            "\"bufferViews\":[{{\"buffer\":0,\"byteOffset\":0,\"byteLength\":36,\"target\":34962}}],",
            "\"accessors\":[{{\"bufferView\":0,\"componentType\":5126,\"count\":3,\"type\":\"VEC3\",",
            "\"min\":[{min0:.6},{min1:.6},{min2:.6}],\"max\":[{max0:.6},{max1:.6},{max2:.6}]}}]}}"
        ),
        id = sentinel_id,
        tier = tier.as_str(),
        bin_len = bin_bytes.len(),
        min0 = min_v[0],
        min1 = min_v[1],
        min2 = min_v[2],
        max0 = max_v[0],
        max1 = max_v[1],
        max2 = max_v[2],
    );

    let mut json_bytes = json_str.into_bytes();
    // Pad JSON chunk to 4-byte boundary with ASCII spaces (0x20 per glTF 2.0 spec)
    while json_bytes.len() % 4 != 0 {
        json_bytes.push(0x20);
    }

    let total_length: u32 = (12 + 8 + json_bytes.len() + 8 + bin_bytes.len()) as u32;
    let mut glb = Vec::with_capacity(total_length as usize);

    // 12-byte GLB header: magic ("glTF"), version (2), total length
    glb.extend_from_slice(&0x46546C67u32.to_le_bytes());
    glb.extend_from_slice(&2u32.to_le_bytes());
    glb.extend_from_slice(&total_length.to_le_bytes());

    // Chunk 0: JSON (0x4E4F534A)
    glb.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    glb.extend_from_slice(&0x4E4F534Au32.to_le_bytes());
    glb.extend_from_slice(&json_bytes);

    // Chunk 1: BIN (0x004E4942)
    glb.extend_from_slice(&(bin_bytes.len() as u32).to_le_bytes());
    glb.extend_from_slice(&0x004E4942u32.to_le_bytes());
    glb.extend_from_slice(&bin_bytes);

    glb
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn z_up_to_y_up_roundtrip_and_handedness() {
        // Test canonical East (+X), North (+Y), Up (+Z) basis vectors
        let p = CanonicalPoint::new(4.25, 7.80, 2.74);
        let g = p.to_gltf();
        assert!((g.x - 4.25).abs() < 1e-12);
        assert!((g.y - 2.74).abs() < 1e-12); // Canonical +Z becomes glTF +Y
        assert!((g.z - (-7.80)).abs() < 1e-12); // Canonical +Y (North) becomes glTF -Z

        let back = g.to_canonical();
        assert!((back.x - p.x).abs() < 1e-12);
        assert!((back.y - p.y).abs() < 1e-12);
        assert!((back.z - p.z).abs() < 1e-12);

        // Verify right-handed cross product is preserved: (X x Y) = Z in both frames
        let ex = CanonicalPoint::new(1.0, 0.0, 0.0).to_gltf();
        let ey = CanonicalPoint::new(0.0, 1.0, 0.0).to_gltf();
        let ez = CanonicalPoint::new(0.0, 0.0, 1.0).to_gltf();
        let cross = GltfPoint {
            x: ex.y * ey.z - ex.z * ey.y,
            y: ex.z * ey.x - ex.x * ey.z,
            z: ex.x * ey.y - ex.y * ey.x,
        };
        assert!((cross.x - ez.x).abs() < 1e-12);
        assert!((cross.y - ez.y).abs() < 1e-12);
        assert!((cross.z - ez.z).abs() < 1e-12);
    }

    #[test]
    fn provenance_enforces_epistemic_honesty() {
        let valid_measured = Provenance {
            tier: VerificationTier::Measured,
            source_type: "laser_tape".into(),
            estimated_accuracy_mm: Some(2.0),
            confidence: 0.99,
        };
        assert!(valid_measured.validate().is_ok());

        let dishonest_inferred = Provenance {
            tier: VerificationTier::Inferred,
            source_type: "manual_estimate".into(),
            estimated_accuracy_mm: Some(200.0),
            confidence: 0.95, // Too high for inferred!
        };
        assert!(dishonest_inferred.validate().is_err());

        let invalid_unknown = Provenance {
            tier: VerificationTier::Unknown,
            source_type: "none".into(),
            estimated_accuracy_mm: Some(10.0), // Unknown cannot claim +/-10mm
            confidence: 0.1,
        };
        assert!(invalid_unknown.validate().is_err());
    }

    #[test]
    fn dimensional_qc_flags_pass_warn_and_fail() {
        let good_room = evaluate_room_qc(&[
            SpanCheck { span_id: "span_x".into(), reference_mm: 4200.0, model_mm: 4206.0 },
            SpanCheck { span_id: "span_y".into(), reference_mm: 3600.0, model_mm: 3592.0 },
            SpanCheck { span_id: "span_z".into(), reference_mm: 2438.0, model_mm: 2442.0 },
        ]);
        assert_eq!(good_room.overall_grade, QcGrade::Pass);
        assert!(good_room.rmse_mm < 10.0);

        let drifted_corridor = evaluate_room_qc(&[
            SpanCheck { span_id: "hall_len".into(), reference_mm: 9500.0, model_mm: 9440.0 },
        ]);
        assert_eq!(drifted_corridor.overall_grade, QcGrade::Fail);
        assert!((drifted_corridor.max_abs_error_mm - 60.0).abs() < 1e-9);
    }

    #[test]
    fn calibration_glb_header_alignment_and_sentinel_id_metadata() {
        let glb = emit_calibration_glb(
            "cal_rig_wall_north",
            VerificationTier::Measured,
            [
                CanonicalPoint::new(0.0, 0.0, 0.0),
                CanonicalPoint::new(1.0, 0.0, 0.0),
                CanonicalPoint::new(0.0, 0.0, 1.0),
            ],
        );

        // Validate GLB binary framing
        assert_eq!(&glb[0..4], b"glTF");
        assert_eq!(u32::from_le_bytes(glb[4..8].try_into().unwrap()), 2);
        let declared_len = u32::from_le_bytes(glb[8..12].try_into().unwrap()) as usize;
        assert_eq!(declared_len, glb.len());
        assert_eq!(glb.len() % 4, 0);

        let json_len = u32::from_le_bytes(glb[12..16].try_into().unwrap()) as usize;
        assert_eq!(&glb[16..20], b"JSON");
        let json_chunk = std::str::from_utf8(&glb[20..20 + json_len]).unwrap();
        assert!(json_chunk.contains("\"sentinel_id\":\"cal_rig_wall_north\""));
        assert!(json_chunk.contains("\"verification_tier\":\"measured\""));

        // Verify BIN chunk marker immediately follows JSON chunk
        let bin_offset = 20 + json_len;
        let bin_len = u32::from_le_bytes(glb[bin_offset..bin_offset + 4].try_into().unwrap()) as usize;
        assert_eq!(&glb[bin_offset + 4..bin_offset + 8], b"BIN\0");
        assert_eq!(bin_len, 36);
    }
}
