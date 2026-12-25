//! Four floats at a time. On the web these are WebAssembly SIMD instructions (NEON on a Quest); elsewhere, plain
//! arrays that the compiler vectorises, so tests run the same algorithm.

use crate::math::Vec3;
use std::ops::*;

#[cfg(target_arch = "wasm32")]
mod imp {
    use core::arch::wasm32::*;
    #[derive(Clone, Copy)]
    #[repr(transparent)]
    pub struct F4(pub v128);
    impl Default for F4 {
        fn default() -> F4 {
            F4::splat(0.0)
        }
    }
    impl F4 {
        #[inline(always)]
        pub fn splat(v: f32) -> F4 {
            F4(f32x4_splat(v))
        }
        #[inline(always)]
        pub fn new(v: [f32; 4]) -> F4 {
            F4(f32x4(v[0], v[1], v[2], v[3]))
        }
        #[inline(always)]
        pub fn array(self) -> [f32; 4] {
            // SAFETY: both are 16 bytes of plain data.
            unsafe { core::mem::transmute(self.0) }
        }
        #[inline(always)]
        pub fn min(self, o: F4) -> F4 {
            F4(f32x4_pmin(self.0, o.0))
        }
        #[inline(always)]
        pub fn max(self, o: F4) -> F4 {
            F4(f32x4_pmax(self.0, o.0))
        }
        #[inline(always)]
        pub fn sqrt(self) -> F4 {
            F4(f32x4_sqrt(self.0))
        }
        /// Per lane: `yes` where `self > 0`, else `no`.
        #[inline(always)]
        pub fn positive(self, yes: F4, no: F4) -> F4 {
            F4(v128_bitselect(yes.0, no.0, f32x4_gt(self.0, f32x4_splat(0.0))))
        }
        /// A bit for each lane that is zero or less.
        #[inline(always)]
        pub fn not_positive(self) -> u32 {
            i32x4_bitmask(f32x4_le(self.0, f32x4_splat(0.0))) as u32
        }
        #[inline(always)]
        pub fn add(self, o: F4) -> F4 {
            F4(f32x4_add(self.0, o.0))
        }
        #[inline(always)]
        pub fn sub(self, o: F4) -> F4 {
            F4(f32x4_sub(self.0, o.0))
        }
        #[inline(always)]
        pub fn mul(self, o: F4) -> F4 {
            F4(f32x4_mul(self.0, o.0))
        }
        #[inline(always)]
        pub fn div(self, o: F4) -> F4 {
            F4(f32x4_div(self.0, o.0))
        }
        #[inline(always)]
        pub fn transpose([a, b, c, d]: [F4; 4]) -> [F4; 4] {
            let (p, q) = (i32x4_shuffle::<0, 4, 1, 5>(a.0, b.0), i32x4_shuffle::<2, 6, 3, 7>(a.0, b.0));
            let (r, s) = (i32x4_shuffle::<0, 4, 1, 5>(c.0, d.0), i32x4_shuffle::<2, 6, 3, 7>(c.0, d.0));
            [
                F4(i64x2_shuffle::<0, 2>(p, r)),
                F4(i64x2_shuffle::<1, 3>(p, r)),
                F4(i64x2_shuffle::<0, 2>(q, s)),
                F4(i64x2_shuffle::<1, 3>(q, s)),
            ]
        }
    }
}

// The same thing in the Quest's native instructions (and this is what runs on an Apple Silicon Mac).
#[cfg(target_arch = "aarch64")]
mod imp {
    use core::arch::aarch64::*;
    #[derive(Clone, Copy)]
    #[repr(transparent)]
    pub struct F4(float32x4_t);
    impl Default for F4 {
        fn default() -> F4 {
            F4::splat(0.0)
        }
    }
    // SAFETY, throughout: NEON is part of every aarch64 CPU, and these only touch their own values.
    impl F4 {
        #[inline(always)]
        pub fn splat(v: f32) -> F4 {
            unsafe { F4(vdupq_n_f32(v)) }
        }
        #[inline(always)]
        pub fn new(v: [f32; 4]) -> F4 {
            unsafe { F4(core::mem::transmute::<[f32; 4], float32x4_t>(v)) }
        }
        #[inline(always)]
        pub fn array(self) -> [f32; 4] {
            unsafe { core::mem::transmute(self.0) }
        }
        #[inline(always)]
        pub fn min(self, o: F4) -> F4 {
            unsafe { F4(vminq_f32(self.0, o.0)) }
        }
        #[inline(always)]
        pub fn max(self, o: F4) -> F4 {
            unsafe { F4(vmaxq_f32(self.0, o.0)) }
        }
        #[inline(always)]
        pub fn sqrt(self) -> F4 {
            unsafe { F4(vsqrtq_f32(self.0)) }
        }
        /// Per lane: `yes` where `self > 0`, else `no`.
        #[inline(always)]
        pub fn positive(self, yes: F4, no: F4) -> F4 {
            unsafe { F4(vbslq_f32(vcgtzq_f32(self.0), yes.0, no.0)) }
        }
        /// A bit for each lane that is zero or less.
        #[inline(always)]
        pub fn not_positive(self) -> u32 {
            unsafe { vaddvq_u32(vandq_u32(vclezq_f32(self.0), core::mem::transmute::<[u32; 4], uint32x4_t>([1, 2, 4, 8]))) }
        }
        #[inline(always)]
        pub fn add(self, o: F4) -> F4 {
            unsafe { F4(vaddq_f32(self.0, o.0)) }
        }
        #[inline(always)]
        pub fn sub(self, o: F4) -> F4 {
            unsafe { F4(vsubq_f32(self.0, o.0)) }
        }
        #[inline(always)]
        pub fn mul(self, o: F4) -> F4 {
            unsafe { F4(vmulq_f32(self.0, o.0)) }
        }
        #[inline(always)]
        pub fn div(self, o: F4) -> F4 {
            unsafe { F4(vdivq_f32(self.0, o.0)) }
        }
        #[inline(always)]
        pub fn transpose([a, b, c, d]: [F4; 4]) -> [F4; 4] {
            unsafe {
                let (p, q) = (vtrnq_f32(a.0, b.0), vtrnq_f32(c.0, d.0));
                let lo = |x, y| F4(vcombine_f32(vget_low_f32(x), vget_low_f32(y)));
                let hi = |x, y| F4(vcombine_f32(vget_high_f32(x), vget_high_f32(y)));
                [lo(p.0, q.0), lo(p.1, q.1), hi(p.0, q.0), hi(p.1, q.1)]
            }
        }
    }
}

#[cfg(not(any(target_arch = "wasm32", target_arch = "aarch64")))]
mod imp {
    #[derive(Clone, Copy, Default)]
    #[repr(C, align(16))]
    pub struct F4([f32; 4]);
    impl F4 {
        #[inline(always)]
        fn zip(self, o: F4, f: impl Fn(f32, f32) -> f32) -> F4 {
            F4(std::array::from_fn(|i| f(self.0[i], o.0[i])))
        }
        #[inline(always)]
        pub fn splat(v: f32) -> F4 {
            F4([v; 4])
        }
        #[inline(always)]
        pub fn new(v: [f32; 4]) -> F4 {
            F4(v)
        }
        #[inline(always)]
        pub fn array(self) -> [f32; 4] {
            self.0
        }
        #[inline(always)]
        pub fn min(self, o: F4) -> F4 {
            self.zip(o, |a, b| if b < a { b } else { a })
        }
        #[inline(always)]
        pub fn max(self, o: F4) -> F4 {
            self.zip(o, |a, b| if a < b { b } else { a })
        }
        #[inline(always)]
        pub fn sqrt(self) -> F4 {
            F4(self.0.map(f32::sqrt))
        }
        /// Per lane: `yes` where `self > 0`, else `no`.
        #[inline(always)]
        pub fn positive(self, yes: F4, no: F4) -> F4 {
            F4(std::array::from_fn(|i| if self.0[i] > 0.0 { yes.0[i] } else { no.0[i] }))
        }
        /// A bit for each lane that is zero or less.
        pub fn not_positive(self) -> u32 {
            (0..4).map(|i| ((self.0[i] <= 0.0) as u32) << i).sum()
        }
        #[inline(always)]
        pub fn add(self, o: F4) -> F4 {
            self.zip(o, |a, b| a + b)
        }
        #[inline(always)]
        pub fn sub(self, o: F4) -> F4 {
            self.zip(o, |a, b| a - b)
        }
        #[inline(always)]
        pub fn mul(self, o: F4) -> F4 {
            self.zip(o, |a, b| a * b)
        }
        #[inline(always)]
        pub fn div(self, o: F4) -> F4 {
            self.zip(o, |a, b| a / b)
        }
        #[inline(always)]
        pub fn transpose(m: [F4; 4]) -> [F4; 4] {
            std::array::from_fn(|r| F4(std::array::from_fn(|c| m[c].0[r])))
        }
    }
}
pub use imp::F4;

macro_rules! ops {
    ($($t:ident $f:ident),*) => { $(impl $t for F4 { type Output = F4; #[inline(always)] fn $f(self, o: F4) -> F4 { F4::$f(self, o) } })* };
}
ops!(Add add, Sub sub, Mul mul, Div div);

impl F4 {
    #[inline(always)]
    pub fn clamp(self, limit: F4) -> F4 {
        self.min(limit).max(F4::default() - limit)
    }
    /// Set one lane. For filling in data, not for inner loops.
    pub fn set(&mut self, lane: usize, v: f32) {
        assert!(lane < 4);
        // SAFETY: an F4 is four floats in a row, and the lane is in range.
        unsafe { *(self as *mut F4).cast::<f32>().add(lane) = v };
    }
}

/// Four vectors, one per lane.
#[derive(Clone, Copy, Default)]
pub struct V4 {
    pub x: F4,
    pub y: F4,
    pub z: F4,
}
impl V4 {
    #[inline(always)]
    pub fn dot(self, o: V4) -> F4 {
        self.x * o.x + self.y * o.y + self.z * o.z
    }
    #[inline(always)]
    pub fn cross(self, o: V4) -> V4 {
        V4 { x: self.y * o.z - self.z * o.y, y: self.z * o.x - self.x * o.z, z: self.x * o.y - self.y * o.x }
    }
    #[inline(always)]
    pub fn add_scaled(self, o: V4, s: F4) -> V4 {
        V4 { x: self.x + o.x * s, y: self.y + o.y * s, z: self.z + o.z * s }
    }
    #[inline(always)]
    pub fn sub_scaled(self, o: V4, s: F4) -> V4 {
        V4 { x: self.x - o.x * s, y: self.y - o.y * s, z: self.z - o.z * s }
    }
    pub fn set(&mut self, lane: usize, v: Vec3) {
        self.x.set(lane, v.x);
        self.y.set(lane, v.y);
        self.z.set(lane, v.z);
    }
}
impl Sub for V4 {
    type Output = V4;
    #[inline(always)]
    fn sub(self, o: V4) -> V4 {
        V4 { x: self.x - o.x, y: self.y - o.y, z: self.z - o.z }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lanes_behave() {
        let r = |i: i32| F4::new([0, 1, 2, 3].map(|c| (i * 4 + c) as f32));
        let t = F4::transpose([r(0), r(1), r(2), r(3)]).map(F4::array);
        for (i, row) in t.iter().enumerate() {
            assert_eq!(*row, [0, 4, 8, 12].map(|v| (v + i) as f32));
        }
        let v = F4::new([-1.0, 0.0, 2.0, -3.0]);
        assert_eq!(v.positive(F4::splat(1.0), F4::splat(9.0)).array(), [9.0, 9.0, 1.0, 9.0]);
        assert_eq!(v.not_positive(), 0b1011);
        assert_eq!(v.clamp(F4::splat(1.5)).array(), [-1.0, 0.0, 1.5, -1.5]);
    }
}
