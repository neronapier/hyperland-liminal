//! Values between two others.
use crate::images::Matrix4;
use crate::style::TransformOp;

/// 2D matrices are taken apart (moving, turning, scaling and skewing), as the specification says. The ones with depth,
/// number by number.
pub(crate) fn lerp_matrix(a: &Matrix4, b: &Matrix4, t: f32) -> Option<TransformOp> {
    let flat = |m: &Matrix4| {
        [2, 3, 6, 7, 8, 9, 11, 14].iter().all(|n| m[*n] == 0.0) && m[10] == 1.0 && m[15] == 1.0
    };
    let mix = |x: f32, y: f32| x * (1.0 - t) + y * t;
    if !flat(a) || !flat(b) {
        return Some(TransformOp::Matrix3d(Box::new(std::array::from_fn(|n| {
            mix(a[n], b[n])
        }))));
    }
    let (mut x, mut y) = (Parts::of(a)?, Parts::of(b)?);
    // The shortest way, and without turning over if it can be avoided.
    if (x.scale.0 < 0.0 && y.scale.1 < 0.0) || (x.scale.1 < 0.0 && y.scale.0 < 0.0) {
        x.scale = (-x.scale.0, -x.scale.1);
        x.angle += if x.angle < 0.0 { 180.0 } else { -180.0 };
    }
    if x.angle == 0.0 {
        x.angle = 360.0;
    }
    if y.angle == 0.0 {
        y.angle = 360.0;
    }
    if (x.angle - y.angle).abs() > 180.0 {
        if x.angle > y.angle {
            x.angle -= 360.0;
        } else {
            y.angle -= 360.0;
        }
    }
    let m: [f32; 4] = std::array::from_fn(|n| mix(x.rest[n], y.rest[n]));
    let (s, c) = mix(x.angle, y.angle).to_radians().sin_cos();
    let scale = (mix(x.scale.0, y.scale.0), mix(x.scale.1, y.scale.1));
    let rotated = [
        m[0] * c + m[2] * s,
        m[1] * c + m[3] * s,
        m[2] * c - m[0] * s,
        m[3] * c - m[1] * s,
    ];
    Some(TransformOp::Matrix([
        rotated[0] * scale.0,
        rotated[1] * scale.0,
        rotated[2] * scale.1,
        rotated[3] * scale.1,
        mix(a[12], b[12]),
        mix(a[13], b[13]),
    ]))
}

struct Parts {
    scale: (f32, f32),
    angle: f32,
    rest: [f32; 4],
}

impl Parts {
    /// `None` if it squashes everything into a line.
    fn of(m: &Matrix4) -> Option<Self> {
        let (mut a, mut b, mut c, mut d) = (m[0], m[1], m[4], m[5]);
        let mut scale = (a.hypot(b), c.hypot(d));
        let determinant = a * d - b * c;
        if determinant == 0.0 || !determinant.is_finite() {
            return None;
        }
        if determinant < 0.0 {
            if a < d {
                scale.0 = -scale.0;
            } else {
                scale.1 = -scale.1;
            }
        }
        (a, b, c, d) = (a / scale.0, b / scale.0, c / scale.1, d / scale.1);
        let angle = b.atan2(a);
        let (s, cos) = (-angle).sin_cos();
        let rest = [
            a * cos + c * s,
            b * cos + d * s,
            c * cos - a * s,
            d * cos - b * s,
        ];
        Some(Self {
            scale,
            angle: angle.to_degrees(),
            rest,
        })
    }
}
