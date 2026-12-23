//! Minimal 3D vector / rigid transform math (no external dependency).

use std::ops::{Add, Mul, Neg, Sub};

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct V3 {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

pub const fn v3(x: f64, y: f64, z: f64) -> V3 {
    V3 { x, y, z }
}

impl V3 {
    pub const X: V3 = v3(1.0, 0.0, 0.0);
    pub const Y: V3 = v3(0.0, 1.0, 0.0);
    pub const Z: V3 = v3(0.0, 0.0, 1.0);
    pub fn dot(self, o: V3) -> f64 {
        self.x * o.x + self.y * o.y + self.z * o.z
    }
    pub fn cross(self, o: V3) -> V3 {
        v3(
            self.y * o.z - self.z * o.y,
            self.z * o.x - self.x * o.z,
            self.x * o.y - self.y * o.x,
        )
    }
    pub fn len(self) -> f64 {
        self.dot(self).sqrt()
    }
    pub fn norm(self) -> V3 {
        let l = self.len();
        if l == 0.0 {
            self
        } else {
            self * (1.0 / l)
        }
    }
    pub fn arr(self) -> [f64; 3] {
        [self.x, self.y, self.z]
    }
}

impl Add for V3 {
    type Output = V3;
    fn add(self, o: V3) -> V3 {
        v3(self.x + o.x, self.y + o.y, self.z + o.z)
    }
}
impl Sub for V3 {
    type Output = V3;
    fn sub(self, o: V3) -> V3 {
        v3(self.x - o.x, self.y - o.y, self.z - o.z)
    }
}
impl Mul<f64> for V3 {
    type Output = V3;
    fn mul(self, s: f64) -> V3 {
        v3(self.x * s, self.y * s, self.z * s)
    }
}
impl Neg for V3 {
    type Output = V3;
    fn neg(self) -> V3 {
        v3(-self.x, -self.y, -self.z)
    }
}

/// Rigid transform `p' = R p + t` (R orthonormal, det +1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform {
    /// Rows of the rotation matrix.
    pub r: [[f64; 3]; 3],
    pub t: V3,
}

impl Default for Transform {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Transform {
    pub const IDENTITY: Transform = Transform {
        r: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        t: v3(0.0, 0.0, 0.0),
    };

    pub fn translation(t: V3) -> Transform {
        Transform {
            t,
            ..Self::IDENTITY
        }
    }
    /// Rotation about +Z by `deg` degrees (counter-clockwise seen from +Z).
    pub fn rot_z(deg: f64) -> Transform {
        let (s, c) = deg.to_radians().sin_cos();
        Transform {
            r: [[c, -s, 0.0], [s, c, 0.0], [0.0, 0.0, 1.0]],
            t: V3::default(),
        }
    }
    pub fn rot_x(deg: f64) -> Transform {
        let (s, c) = deg.to_radians().sin_cos();
        Transform {
            r: [[1.0, 0.0, 0.0], [0.0, c, -s], [0.0, s, c]],
            t: V3::default(),
        }
    }
    pub fn rot_y(deg: f64) -> Transform {
        let (s, c) = deg.to_radians().sin_cos();
        Transform {
            r: [[c, 0.0, s], [0.0, 1.0, 0.0], [-s, 0.0, c]],
            t: V3::default(),
        }
    }
    /// Frame from an origin, a Z axis and an X reference direction (STEP AXIS2_PLACEMENT_3D semantics).
    pub fn from_axes(origin: V3, axis: V3, ref_dir: V3) -> Transform {
        let z = axis.norm();
        let x = (ref_dir - z * ref_dir.dot(z)).norm();
        let x = if x.len() < 0.5 { any_perp(z) } else { x };
        let y = z.cross(x);
        Transform {
            r: [[x.x, y.x, z.x], [x.y, y.y, z.y], [x.z, y.z, z.z]],
            t: origin,
        }
    }
    pub fn col(&self, i: usize) -> V3 {
        v3(self.r[0][i], self.r[1][i], self.r[2][i])
    }
    pub fn apply_vec(&self, v: V3) -> V3 {
        v3(
            self.r[0][0] * v.x + self.r[0][1] * v.y + self.r[0][2] * v.z,
            self.r[1][0] * v.x + self.r[1][1] * v.y + self.r[1][2] * v.z,
            self.r[2][0] * v.x + self.r[2][1] * v.y + self.r[2][2] * v.z,
        )
    }
    pub fn apply(&self, p: V3) -> V3 {
        self.apply_vec(p) + self.t
    }
    /// `self ∘ o` – apply `o` first, then `self`.
    pub fn then_after(&self, o: &Transform) -> Transform {
        let mut r = [[0.0; 3]; 3];
        for (i, row) in r.iter_mut().enumerate() {
            for (j, v) in row.iter_mut().enumerate() {
                *v = (0..3).map(|k| self.r[i][k] * o.r[k][j]).sum();
            }
        }
        Transform {
            r,
            t: self.apply(o.t),
        }
    }
    pub fn inverse(&self) -> Transform {
        let mut r = [[0.0; 3]; 3];
        for (i, row) in r.iter_mut().enumerate() {
            for (j, v) in row.iter_mut().enumerate() {
                *v = self.r[j][i];
            }
        }
        let inv = Transform {
            r,
            t: V3::default(),
        };
        Transform {
            r,
            t: -inv.apply_vec(self.t),
        }
    }
    pub fn approx_eq(&self, o: &Transform, eps: f64) -> bool {
        (0..3).all(|i| (0..3).all(|j| (self.r[i][j] - o.r[i][j]).abs() < eps))
            && (self.t - o.t).len() < eps
    }
}

pub fn any_perp(z: V3) -> V3 {
    let a = if z.x.abs() < 0.9 { V3::X } else { V3::Y };
    (a - z * a.dot(z)).norm()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn compose_inverse() {
        let a = Transform::rot_z(30.0).then_after(&Transform::translation(v3(1.0, 2.0, 3.0)));
        let b = Transform::rot_y(180.0);
        let c = a.then_after(&b);
        let p = v3(0.3, -0.7, 2.0);
        assert!((c.apply(p) - a.apply(b.apply(p))).len() < 1e-12);
        assert!(c
            .inverse()
            .then_after(&c)
            .approx_eq(&Transform::IDENTITY, 1e-12));
        let f = Transform::from_axes(v3(1.0, 0.0, 0.0), V3::Z, V3::Y);
        assert!((f.apply(V3::X) - v3(1.0, 1.0, 0.0)).len() < 1e-12);
    }
}
