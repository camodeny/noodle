//! Math: only what the engine uses, all `f32`, right-handed, Y up, -Z forward.

use std::ops::*;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(C)]
pub struct Vec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

pub const fn vec3(x: f32, y: f32, z: f32) -> Vec3 {
    Vec3 { x, y, z }
}

impl Vec3 {
    pub const ZERO: Vec3 = vec3(0.0, 0.0, 0.0);
    pub const ONE: Vec3 = vec3(1.0, 1.0, 1.0);
    pub const X: Vec3 = vec3(1.0, 0.0, 0.0);
    pub const Y: Vec3 = vec3(0.0, 1.0, 0.0);
    pub const Z: Vec3 = vec3(0.0, 0.0, 1.0);

    pub const fn splat(v: f32) -> Vec3 {
        vec3(v, v, v)
    }
    #[inline]
    pub fn dot(self, o: Vec3) -> f32 {
        self.x * o.x + self.y * o.y + self.z * o.z
    }
    #[inline]
    pub fn cross(self, o: Vec3) -> Vec3 {
        vec3(self.y * o.z - self.z * o.y, self.z * o.x - self.x * o.z, self.x * o.y - self.y * o.x)
    }
    #[inline]
    pub fn len2(self) -> f32 {
        self.dot(self)
    }
    #[inline]
    pub fn len(self) -> f32 {
        self.len2().sqrt()
    }
    pub fn distance(self, o: Vec3) -> f32 {
        (self - o).len()
    }
    /// Unit vector, or zero when there is no direction.
    #[inline]
    pub fn normalize(self) -> Vec3 {
        let l = self.len();
        if l > 1e-9 { self * (1.0 / l) } else { Vec3::ZERO }
    }
    #[inline]
    pub fn min(self, o: Vec3) -> Vec3 {
        vec3(self.x.min(o.x), self.y.min(o.y), self.z.min(o.z))
    }
    #[inline]
    pub fn max(self, o: Vec3) -> Vec3 {
        vec3(self.x.max(o.x), self.y.max(o.y), self.z.max(o.z))
    }
    pub fn abs(self) -> Vec3 {
        vec3(self.x.abs(), self.y.abs(), self.z.abs())
    }
    pub fn max_element(self) -> f32 {
        self.x.max(self.y).max(self.z)
    }
    /// Without the vertical part.
    pub fn flat(self) -> Vec3 {
        vec3(self.x, 0.0, self.z)
    }
    pub fn clamp_len(self, max: f32) -> Vec3 {
        let l = self.len();
        if l > max { self * (max / l) } else { self }
    }
    pub fn lerp(self, o: Vec3, t: f32) -> Vec3 {
        self + (o - self) * t
    }
    /// Any unit vector perpendicular to this unit vector.
    pub fn any_perp(self) -> Vec3 {
        if self.x.abs() > 0.577 { vec3(self.y, -self.x, 0.0).normalize() } else { vec3(0.0, self.z, -self.y).normalize() }
    }
    pub fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite() && self.z.is_finite()
    }
}

macro_rules! vec_op {
    ($t:ident, $f:ident, $ta:ident, $fa:ident, $op:tt) => {
        impl $t for Vec3 { type Output = Vec3; #[inline] fn $f(self, o: Vec3) -> Vec3 { vec3(self.x $op o.x, self.y $op o.y, self.z $op o.z) } }
        impl $ta for Vec3 { #[inline] fn $fa(&mut self, o: Vec3) { *self = *self $op o; } }
    };
}
vec_op!(Add, add, AddAssign, add_assign, +);
vec_op!(Sub, sub, SubAssign, sub_assign, -);
vec_op!(Mul, mul, MulAssign, mul_assign, *);
impl Mul<f32> for Vec3 {
    type Output = Vec3;
    #[inline]
    fn mul(self, s: f32) -> Vec3 {
        vec3(self.x * s, self.y * s, self.z * s)
    }
}
impl MulAssign<f32> for Vec3 {
    #[inline]
    fn mul_assign(&mut self, s: f32) {
        *self = *self * s;
    }
}
impl Div<f32> for Vec3 {
    type Output = Vec3;
    fn div(self, s: f32) -> Vec3 {
        self * (1.0 / s)
    }
}
impl Neg for Vec3 {
    type Output = Vec3;
    #[inline]
    fn neg(self) -> Vec3 {
        vec3(-self.x, -self.y, -self.z)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(C)]
pub struct Quat {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub w: f32,
}

impl Default for Quat {
    fn default() -> Self {
        Quat::IDENTITY
    }
}

impl Quat {
    pub const IDENTITY: Quat = Quat { x: 0.0, y: 0.0, z: 0.0, w: 1.0 };

    pub fn axis_angle(axis: Vec3, angle: f32) -> Quat {
        let (s, c) = (angle * 0.5).sin_cos();
        Quat { x: axis.x * s, y: axis.y * s, z: axis.z * s, w: c }
    }
    pub fn rot_x(a: f32) -> Quat {
        Quat::axis_angle(Vec3::X, a)
    }
    pub fn rot_y(a: f32) -> Quat {
        Quat::axis_angle(Vec3::Y, a)
    }
    pub fn rot_z(a: f32) -> Quat {
        Quat::axis_angle(Vec3::Z, a)
    }
    /// Shortest rotation taking unit vector `a` to unit vector `b`.
    pub fn from_to(a: Vec3, b: Vec3) -> Quat {
        let d = a.dot(b);
        if d < -0.9999 {
            return Quat::axis_angle(a.any_perp(), std::f32::consts::PI);
        }
        let c = a.cross(b);
        Quat { x: c.x, y: c.y, z: c.z, w: 1.0 + d }.normalize()
    }
    /// The rotation vector (axis times angle), taking the short way round.
    pub fn to_rotation_vector(self) -> Vec3 {
        let q = if self.w < 0.0 { Quat { x: -self.x, y: -self.y, z: -self.z, w: -self.w } } else { self };
        let v = vec3(q.x, q.y, q.z);
        let s = v.len();
        if s < 1e-7 { v * 2.0 } else { v * (2.0 * s.atan2(q.w) / s) }
    }
    #[inline]
    pub fn conj(self) -> Quat {
        Quat { x: -self.x, y: -self.y, z: -self.z, w: self.w }
    }
    pub fn normalize(self) -> Quat {
        let l = (self.x * self.x + self.y * self.y + self.z * self.z + self.w * self.w).sqrt();
        if l < 1e-9 {
            return Quat::IDENTITY;
        }
        let i = 1.0 / l;
        Quat { x: self.x * i, y: self.y * i, z: self.z * i, w: self.w * i }
    }
    pub fn is_finite(self) -> bool {
        (self.x + self.y + self.z + self.w).is_finite()
    }
    /// Advance by a small rotation vector.
    pub fn integrate(self, w: Vec3) -> Quat {
        let d = Quat { x: w.x * 0.5, y: w.y * 0.5, z: w.z * 0.5, w: 0.0 } * self;
        Quat { x: self.x + d.x, y: self.y + d.y, z: self.z + d.z, w: self.w + d.w }.normalize()
    }
    pub fn forward(self) -> Vec3 {
        self * vec3(0.0, 0.0, -1.0)
    }
}

impl Mul for Quat {
    type Output = Quat;
    #[inline]
    fn mul(self, b: Quat) -> Quat {
        let a = self;
        Quat {
            x: a.w * b.x + a.x * b.w + a.y * b.z - a.z * b.y,
            y: a.w * b.y - a.x * b.z + a.y * b.w + a.z * b.x,
            z: a.w * b.z + a.x * b.y - a.y * b.x + a.z * b.w,
            w: a.w * b.w - a.x * b.x - a.y * b.y - a.z * b.z,
        }
    }
}
impl Mul<Vec3> for Quat {
    type Output = Vec3;
    #[inline]
    fn mul(self, v: Vec3) -> Vec3 {
        let u = vec3(self.x, self.y, self.z);
        let t = u.cross(v) * 2.0;
        v + t * self.w + u.cross(t)
    }
}

/// Column-major 3x3.
#[derive(Clone, Copy, Debug, Default)]
pub struct Mat3 {
    pub x: Vec3,
    pub y: Vec3,
    pub z: Vec3,
}

impl Mat3 {
    pub const ZERO: Mat3 = Mat3 { x: Vec3::ZERO, y: Vec3::ZERO, z: Vec3::ZERO };
    pub fn from_quat(q: Quat) -> Mat3 {
        let (x2, y2, z2) = (q.x + q.x, q.y + q.y, q.z + q.z);
        let (xx, xy, xz) = (q.x * x2, q.x * y2, q.x * z2);
        let (yy, yz, zz) = (q.y * y2, q.y * z2, q.z * z2);
        let (wx, wy, wz) = (q.w * x2, q.w * y2, q.w * z2);
        Mat3 {
            x: vec3(1.0 - (yy + zz), xy + wz, xz - wy),
            y: vec3(xy - wz, 1.0 - (xx + zz), yz + wx),
            z: vec3(xz + wy, yz - wx, 1.0 - (xx + yy)),
        }
    }
    /// `R * diag(d) * R^T`, for turning a local inertia into a world one.
    pub fn rotated_diag(r: &Mat3, d: Vec3) -> Mat3 {
        let (a, b, c) = (r.x * d.x, r.y * d.y, r.z * d.z);
        Mat3 {
            x: a * r.x.x + b * r.y.x + c * r.z.x,
            y: a * r.x.y + b * r.y.y + c * r.z.y,
            z: a * r.x.z + b * r.y.z + c * r.z.z,
        }
    }
    /// Transpose times vector (the inverse rotation).
    #[inline]
    pub fn tmul(&self, v: Vec3) -> Vec3 {
        vec3(self.x.dot(v), self.y.dot(v), self.z.dot(v))
    }
}
impl Mul<Vec3> for Mat3 {
    type Output = Vec3;
    #[inline]
    fn mul(self, v: Vec3) -> Vec3 {
        self.x * v.x + self.y * v.y + self.z * v.z
    }
}

/// Column-major 4x4, only used for cameras.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct Mat4(pub [f32; 16]);

impl Default for Mat4 {
    fn default() -> Self {
        let mut m = [0.0; 16];
        (m[0], m[5], m[10], m[15]) = (1.0, 1.0, 1.0, 1.0);
        Mat4(m)
    }
}

impl Mat4 {
    /// World-to-view for a camera at `t`.
    pub fn view(pos: Vec3, rot: Quat) -> Mat4 {
        let r = Mat3::from_quat(rot);
        let p = -r.tmul(pos);
        Mat4([
            r.x.x, r.y.x, r.z.x, 0.0, r.x.y, r.y.y, r.z.y, 0.0, r.x.z, r.y.z, r.z.z, 0.0, p.x, p.y, p.z, 1.0,
        ])
    }
    pub fn perspective(fov_y: f32, aspect: f32, near: f32, far: f32) -> Mat4 {
        let f = 1.0 / (fov_y * 0.5).tan();
        let mut m = [0.0; 16];
        m[0] = f / aspect;
        m[5] = f;
        m[10] = (far + near) / (near - far);
        m[11] = -1.0;
        m[14] = 2.0 * far * near / (near - far);
        Mat4(m)
    }
    pub fn ortho(half: f32, near: f32, far: f32) -> Mat4 {
        let mut m = Mat4::default().0;
        m[0] = 1.0 / half;
        m[5] = 1.0 / half;
        m[10] = -2.0 / (far - near);
        m[14] = -(far + near) / (far - near);
        Mat4(m)
    }
    /// Row `i` as (xyz, w), for pulling out frustum planes.
    pub fn row(&self, i: usize) -> (Vec3, f32) {
        let m = &self.0;
        (vec3(m[i], m[4 + i], m[8 + i]), m[12 + i])
    }
}
impl Mul for Mat4 {
    type Output = Mat4;
    fn mul(self, o: Mat4) -> Mat4 {
        let mut r = [0.0; 16];
        for c in 0..4 {
            for i in 0..4 {
                r[c * 4 + i] = (0..4).map(|k| self.0[k * 4 + i] * o.0[c * 4 + k]).sum();
            }
        }
        Mat4(r)
    }
}

/// Position, rotation, scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform {
    pub pos: Vec3,
    pub rot: Quat,
    pub scale: Vec3,
}

impl Default for Transform {
    fn default() -> Self {
        Transform { pos: Vec3::ZERO, rot: Quat::IDENTITY, scale: Vec3::ONE }
    }
}

impl Transform {
    pub fn new(pos: Vec3, rot: Quat) -> Self {
        Transform { pos, rot, scale: Vec3::ONE }
    }
    pub fn at(pos: Vec3) -> Self {
        Transform { pos, ..Default::default() }
    }
    pub fn xyz(x: f32, y: f32, z: f32) -> Self {
        Transform::at(vec3(x, y, z))
    }
    pub fn scaled(mut self, scale: Vec3) -> Self {
        self.scale = scale;
        self
    }
    pub fn forward(&self) -> Vec3 {
        self.rot.forward()
    }
    pub fn right(&self) -> Vec3 {
        self.rot * Vec3::X
    }
    pub fn point(&self, p: Vec3) -> Vec3 {
        self.pos + self.rot * (p * self.scale)
    }
    /// `child` in this frame. Scale is taken from the child only.
    pub fn compose(&self, child: &Transform) -> Transform {
        Transform { pos: self.pos + self.rot * child.pos, rot: (self.rot * child.rot).normalize(), scale: child.scale }
    }
    /// The pose of `world` as seen from this frame (inverse of `compose`).
    pub fn relative(&self, world: &Transform) -> Transform {
        let inv = self.rot.conj();
        Transform { pos: inv * (world.pos - self.pos), rot: (inv * world.rot).normalize(), scale: world.scale }
    }
    /// A unit box stretched between two points; how the engine draws lasers and arcs.
    pub fn segment(a: Vec3, b: Vec3, width: f32) -> Transform {
        let d = b - a;
        Transform { pos: (a + b) * 0.5, rot: Quat::from_to(Vec3::Z, d.normalize()), scale: vec3(width, width, d.len()) }
    }
}
