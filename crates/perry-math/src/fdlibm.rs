//! A literal port of V8 14.6 `src/base/ieee754.cc` (Node 26's `Math`
//! functions other than `pow` and `hypot`).
//!
//! The C source is fdlibm (Sun Microsystems 1993, FreeBSD msun revisions for
//! `log2`, `log10` and `cbrt`), whose notice is kept below as it asks. Every
//! function below follows the C
//! line for line: same branches, same word manipulation, same operation
//! order. The one deliberate difference: where the C returns
//! `std::numeric_limits<double>::signaling_NaN()` this port returns the
//! canonical quiet NaN. A signalling NaN would turn into `0x7FFC...` the first
//! time arithmetic quiets it, which is a NaN-box tag in perry's value
//! encoding; JavaScript cannot tell NaNs apart, so the result is the same.
//!
//! Multiply-adds go through [`madd`] exactly where clang (`-ffp-contract=on`,
//! V8's build) contracts `a * b + c` inside one C expression, preferring the
//! left operand when both are products. On x86-64 `madd` is a multiply and an
//! add, so the port equals the C compiled without FMA; on aarch64 it is one
//! fused multiply-add, as V8's arm64 build. Where both factors are
//! compile-time constants clang folds the product first and no FMA remains,
//! so those sites stay plain.

// ====================================================
// Copyright (C) 1993 by Sun Microsystems, Inc. All rights reserved.
//
// Developed at SunSoft, a Sun Microsystems, Inc. business.
// Permission to use, copy, modify, and distribute this
// software is freely granted, provided that this notice
// is preserved.
// ====================================================

use crate::{from_words, hi, lo, madd, with_hi, with_lo};

/// The NaN that the C writes `x - x`, for an infinite or NaN `x`.
#[inline(always)]
fn nan_of(x: f64) -> f64 {
    x + -x
}

#[inline(always)]
fn fabs(x: f64) -> f64 {
    f64::from_bits(x.to_bits() & 0x7FFF_FFFF_FFFF_FFFF)
}

// --------------------------------------------------------------------------
// __ieee754_rem_pio2(x, y): x - n*pi/2 = y[0] + y[1], returns n.

static TWO_OVER_PI: [i32; 66] = [
    0xA2F983, 0x6E4E44, 0x1529FC, 0x2757D1, 0xF534DD, 0xC0DB62, 0x95993C, 0x439041, 0xFE5163,
    0xABDEBB, 0xC561B7, 0x246E3A, 0x424DD2, 0xE00649, 0x2EEA09, 0xD1921C, 0xFE1DEB, 0x1CB129,
    0xA73EE8, 0x8235F5, 0x2EBB44, 0x84E99C, 0x7026B4, 0x5F7E41, 0x3991D6, 0x398353, 0x39F49C,
    0x845F8B, 0xBDF928, 0x3B1FF8, 0x97FFDE, 0x05980F, 0xEF2F11, 0x8B5A0A, 0x6D1F6D, 0x367ECF,
    0x27CB09, 0xB74F46, 0x3F669E, 0x5FEA2D, 0x7527BA, 0xC7EBE5, 0xF17B3D, 0x0739F7, 0x8A5292,
    0xEA6BFB, 0x5FB11F, 0x8D5D08, 0x560330, 0x46FC7B, 0x6BABF0, 0xCFBC20, 0x9AF436, 0x1DA9E3,
    0x91615E, 0xE61B08, 0x659985, 0x5F14A0, 0x68408D, 0xFFD880, 0x4D7327, 0x310606, 0x1556CA,
    0x73A8C9, 0x60E27B, 0xC08C6B,
];

static NPIO2_HW: [i32; 32] = [
    0x3FF921FB, 0x400921FB, 0x4012D97C, 0x401921FB, 0x401F6A7A, 0x4022D97C, 0x4025FDBB, 0x402921FB,
    0x402C463A, 0x402F6A7A, 0x4031475C, 0x4032D97C, 0x40346B9C, 0x4035FDBB, 0x40378FDB, 0x403921FB,
    0x403AB41B, 0x403C463A, 0x403DD85A, 0x403F6A7A, 0x40407E4C, 0x4041475C, 0x4042106C, 0x4042D97C,
    0x4043A28C, 0x40446B9C, 0x404534AC, 0x4045FDBB, 0x4046C6CB, 0x40478FDB, 0x404858EB, 0x404921FB,
];

fn ieee754_rem_pio2(x: f64, y: &mut [f64; 2]) -> i32 {
    const ZERO: f64 = 0.0;
    const HALF: f64 = 5.0e-01;
    const TWO24: f64 = 16777216.0;
    const INVPIO2: f64 = std::f64::consts::FRAC_2_PI;
    const PIO2_1: f64 = 1.5707963267341256e+00;
    const PIO2_1T: f64 = 6.077100506506192e-11;
    const PIO2_2: f64 = 6.077100506303966e-11;
    const PIO2_2T: f64 = 2.0222662487959506e-21;
    const PIO2_3: f64 = 2.0222662487111665e-21;
    const PIO2_3T: f64 = 8.4784276603689e-32;

    let mut z: f64 = 0.0;
    let mut tx = [0.0f64; 3];
    let hx = hi(x);
    let ix = hx & 0x7FFF_FFFF;
    if ix <= 0x3FE921FB {
        y[0] = x;
        y[1] = 0.0;
        return 0;
    }
    if ix < 0x4002D97C {
        // |x| < 3pi/4, special case with n=+-1
        if hx > 0 {
            z = x - PIO2_1;
            if ix != 0x3FF921FB {
                y[0] = z - PIO2_1T;
                y[1] = (z - y[0]) - PIO2_1T;
            } else {
                z -= PIO2_2;
                y[0] = z - PIO2_2T;
                y[1] = (z - y[0]) - PIO2_2T;
            }
            return 1;
        } else {
            z = x + PIO2_1;
            if ix != 0x3FF921FB {
                y[0] = z + PIO2_1T;
                y[1] = (z - y[0]) + PIO2_1T;
            } else {
                z += PIO2_2;
                y[0] = z + PIO2_2T;
                y[1] = (z - y[0]) + PIO2_2T;
            }
            return -1;
        }
    }
    if ix <= 0x413921FB {
        // |x| ~<= 2^19*(pi/2), medium size
        let mut t = fabs(x);
        let n = madd(t, INVPIO2, HALF) as i32;
        let fnn = n as f64;
        let mut r = madd(-fnn, PIO2_1, t);
        let mut w = fnn * PIO2_1T; // 1st round good to 85 bit
        if n < 32 && ix != NPIO2_HW[(n - 1) as usize] {
            y[0] = r - w;
        } else {
            let j = ix >> 20;
            y[0] = r - w;
            let mut high = hi(y[0]) as u32;
            let mut i = j - ((high >> 20) & 0x7FF) as i32;
            if i > 16 {
                // 2nd iteration needed, good to 118
                t = r;
                w = fnn * PIO2_2;
                r = t - w;
                w = madd(fnn, PIO2_2T, -((t - r) - w));
                y[0] = r - w;
                high = hi(y[0]) as u32;
                i = j - ((high >> 20) & 0x7FF) as i32;
                if i > 49 {
                    // 3rd iteration need, 151 bits acc
                    t = r;
                    w = fnn * PIO2_3;
                    r = t - w;
                    w = madd(fnn, PIO2_3T, -((t - r) - w));
                    y[0] = r - w;
                }
            }
        }
        y[1] = (r - y[0]) - w;
        if hx < 0 {
            y[0] = -y[0];
            y[1] = -y[1];
            return -n;
        } else {
            return n;
        }
    }
    // all other (large) arguments
    if ix >= 0x7FF0_0000 {
        // x is inf or NaN
        y[0] = nan_of(x);
        y[1] = y[0];
        return 0;
    }
    // set z = scalbn(|x|,ilogb(x)-23)
    let low = lo(x);
    z = with_lo(z, low);
    let e0 = (ix >> 20) - 1046; // e0 = ilogb(z)-23;
    z = with_hi(z, (ix - ((e0 as u32) << 20) as i32) as u32);
    for item in tx.iter_mut().take(2) {
        *item = (z as i32) as f64;
        z = (z - *item) * TWO24;
    }
    tx[2] = z;
    let mut nx = 3usize;
    while tx[nx - 1] == ZERO {
        nx -= 1; // skip zero term
    }
    let n = kernel_rem_pio2(&tx, y, e0, nx as i32, &TWO_OVER_PI);
    if hx < 0 {
        y[0] = -y[0];
        y[1] = -y[1];
        return -n;
    }
    n
}

/// `__kernel_rem_pio2` with `prec == 2` (the only precision
/// `__ieee754_rem_pio2` asks for: 53-bit double, `jk = init_jk[2] = 4`).
fn kernel_rem_pio2(x: &[f64; 3], y: &mut [f64; 2], e0: i32, nx: i32, ipio2: &[i32; 66]) -> i32 {
    static PIO2: [f64; 8] = [
        1.570796251296997e+00,  // 0x3FF921FB, 0x40000000
        7.549789415861596e-08,  // 0x3E74442D, 0x00000000
        5.390302529957765e-15,  // 0x3CF84698, 0x80000000
        3.282003415807913e-22,  // 0x3B78CC51, 0x60000000
        1.270655753080676e-29,  // 0x39F01B83, 0x80000000
        1.2293330898111133e-36, // 0x387A2520, 0x40000000
        2.7337005381646456e-44, // 0x36E38222, 0x80000000
        2.1674168387780482e-51, // 0x3569F31D, 0x00000000
    ];
    const ZERO: f64 = 0.0;
    const ONE: f64 = 1.0;
    const TWO24: f64 = 16777216.0;
    const TWON24: f64 = 5.960464477539063e-8;

    let mut iq = [0i32; 20];
    let mut f = [0.0f64; 20];
    let mut fq = [0.0f64; 20];
    let mut q = [0.0f64; 20];

    // initialize jk
    let jk: i32 = 4;
    let jp = jk;

    // determine jx,jv,q0, note that 3>q0
    let jx = nx - 1;
    let mut jv = (e0 - 3) / 24;
    if jv < 0 {
        jv = 0;
    }
    let mut q0 = e0 - 24 * (jv + 1);

    // set up f[0] to f[jx+jk] where f[jx+jk] = ipio2[jv+jk]
    let mut j = jv - jx;
    let m = jx + jk;
    let mut i = 0;
    while i <= m {
        f[i as usize] = if j < 0 {
            ZERO
        } else {
            ipio2[j as usize] as f64
        };
        i += 1;
        j += 1;
    }

    // compute q[0],q[1],...q[jk]
    for i in 0..=jk {
        let mut fw = 0.0;
        for j in 0..=jx {
            fw = madd(x[j as usize], f[(jx + i - j) as usize], fw);
        }
        q[i as usize] = fw;
    }

    let mut jz = jk;
    let mut z;
    let mut n;
    let mut ih;
    loop {
        // recompute:
        // distill q[] into iq[] reversingly
        let mut i = 0usize;
        let mut j = jz;
        z = q[jz as usize];
        while j > 0 {
            let fw = ((TWON24 * z) as i32) as f64;
            iq[i] = madd(-TWO24, fw, z) as i32;
            z = q[(j - 1) as usize] + fw;
            i += 1;
            j -= 1;
        }

        // compute n
        z = libm::scalbn(z, q0); // actual value of z
        z = madd(-8.0, libm::floor(z * 0.125), z); // trim off integer >= 8
        n = z as i32;
        z -= n as f64;
        ih = 0;
        if q0 > 0 {
            // need iq[jz-1] to determine n
            let i = iq[(jz - 1) as usize] >> (24 - q0);
            n += i;
            iq[(jz - 1) as usize] -= i << (24 - q0);
            ih = iq[(jz - 1) as usize] >> (23 - q0);
        } else if q0 == 0 {
            ih = iq[(jz - 1) as usize] >> 23;
        } else if z >= 0.5 {
            ih = 2;
        }

        if ih > 0 {
            // q > 0.5
            n += 1;
            let mut carry = 0;
            for item in iq.iter_mut().take(jz as usize) {
                // compute 1-q
                let j = *item;
                if carry == 0 {
                    if j != 0 {
                        carry = 1;
                        *item = 0x0100_0000 - j;
                    }
                } else {
                    *item = 0x00FF_FFFF - j;
                }
            }
            if q0 > 0 {
                // rare case: chance is 1 in 12
                match q0 {
                    1 => iq[(jz - 1) as usize] &= 0x7FFFFF,
                    2 => iq[(jz - 1) as usize] &= 0x3FFFFF,
                    _ => {}
                }
            }
            if ih == 2 {
                z = ONE - z;
                if carry != 0 {
                    z -= libm::scalbn(ONE, q0);
                }
            }
        }

        // check if recomputation is needed
        if z == ZERO {
            let mut j = 0;
            let mut i = jz - 1;
            while i >= jk {
                j |= iq[i as usize];
                i -= 1;
            }
            if j == 0 {
                // need recomputation
                let mut k = 1;
                while jk >= k && iq[(jk - k) as usize] == 0 {
                    k += 1; // k = no. of terms needed
                }
                for i in (jz + 1)..=(jz + k) {
                    // add q[jz+1] to q[jz+k]
                    f[(jx + i) as usize] = ipio2[(jv + i) as usize] as f64;
                    let mut fw = 0.0;
                    for j in 0..=jx {
                        fw = madd(x[j as usize], f[(jx + i - j) as usize], fw);
                    }
                    q[i as usize] = fw;
                }
                jz += k;
                continue;
            }
        }
        break;
    }

    // chop off zero terms
    if z == 0.0 {
        jz -= 1;
        q0 -= 24;
        while iq[jz as usize] == 0 {
            jz -= 1;
            q0 -= 24;
        }
    } else {
        // break z into 24-bit if necessary
        z = libm::scalbn(z, -q0);
        if z >= TWO24 {
            let fw = ((TWON24 * z) as i32) as f64;
            iq[jz as usize] = madd(-TWO24, fw, z) as i32;
            jz += 1;
            q0 += 24;
            iq[jz as usize] = fw as i32;
        } else {
            iq[jz as usize] = z as i32;
        }
    }

    // convert integer "bit" chunk to floating-point value
    let mut fw = libm::scalbn(ONE, q0);
    let mut i = jz;
    while i >= 0 {
        q[i as usize] = fw * iq[i as usize] as f64;
        fw *= TWON24;
        i -= 1;
    }

    // compute PIo2[0,...,jp]*q[jz,...,0]
    let mut i = jz;
    while i >= 0 {
        let mut fw = 0.0;
        let mut k = 0;
        while k <= jp && k <= jz - i {
            fw = madd(PIO2[k as usize], q[(i + k) as usize], fw);
            k += 1;
        }
        fq[(jz - i) as usize] = fw;
        i -= 1;
    }

    // compress fq[] into y[] (prec 2)
    let mut fw = 0.0;
    let mut i = jz;
    while i >= 0 {
        fw += fq[i as usize];
        i -= 1;
    }
    y[0] = if ih == 0 { fw } else { -fw };
    fw = fq[0] - fw;
    for i in 1..=jz {
        fw += fq[i as usize];
    }
    y[1] = if ih == 0 { fw } else { -fw };
    n & 7
}

fn kernel_cos(x: f64, y: f64) -> f64 {
    const ONE: f64 = 1.0;
    const C1: f64 = 4.16666666666666e-02;
    const C2: f64 = -1.388888888887411e-03;
    const C3: f64 = 2.480158728947673e-05;
    const C4: f64 = -2.7557314351390663e-07;
    const C5: f64 = 2.087572321298175e-09;
    const C6: f64 = -1.1359647557788195e-11;

    let ix = hi(x) & 0x7FFF_FFFF;
    if ix < 0x3E40_0000 {
        // |x| < 2**-27; generate inexact
        if (x as i32) == 0 {
            return ONE;
        }
    }
    let z = x * x;
    let r = z * madd(
        z,
        madd(z, madd(z, madd(z, madd(z, C6, C5), C4), C3), C2),
        C1,
    );
    if ix < 0x3FD33333 {
        // if |x| < 0.3
        ONE - madd(0.5, z, -madd(z, r, -(x * y)))
    } else {
        let qx = if ix > 0x3FE90000 {
            0.28125
        } else {
            from_words((ix - 0x0020_0000) as u32, 0) // x/4
        };
        let iz = madd(0.5, z, -qx);
        let a = ONE - qx;
        a - (iz - madd(z, r, -(x * y)))
    }
}

fn kernel_sin(x: f64, y: f64, iy: i32) -> f64 {
    const HALF: f64 = 5.0e-01;
    const S1: f64 = -1.6666666666666632e-01;
    const S2: f64 = 8.33333333332249e-03;
    const S3: f64 = -1.984126982985795e-04;
    const S4: f64 = 2.7557313707070068e-06;
    const S5: f64 = -2.5050760253406863e-08;
    const S6: f64 = 1.58969099521155e-10;

    let ix = hi(x) & 0x7FFF_FFFF;
    if ix < 0x3E40_0000 {
        // |x| < 2**-27; generate inexact
        if (x as i32) == 0 {
            return x;
        }
    }
    let z = x * x;
    let v = z * x;
    let r = madd(z, madd(z, madd(z, madd(z, S6, S5), S4), S3), S2);
    if iy == 0 {
        madd(v, madd(z, r, S1), x)
    } else {
        x - madd(-v, S1, madd(z, madd(HALF, y, -(v * r)), -y))
    }
}

fn kernel_tan(mut x: f64, mut y: f64, iy: i32) -> f64 {
    static T: [f64; 13] = [
        3.333333333333341e-01,   // 3FD55555, 55555563
        1.3333333333320124e-01,  // 3FC11111, 1110FE7A
        5.396825397622605e-02,   // 3FABA1BA, 1BB341FE
        2.1869488294859542e-02,  // 3F9664F4, 8406D637
        8.8632398235993e-03,     // 3F8226E3, E96E8493
        3.5920791075913124e-03,  // 3F6D6D22, C9560328
        1.4562094543252903e-03,  // 3F57DBC8, FEE08315
        5.880412408202641e-04,   // 3F4344D8, F2F26501
        2.464631348184699e-04,   // 3F3026F7, 1A8D1068
        7.817944429395571e-05,   // 3F147E88, A03792A6
        7.140724913826082e-05,   // 3F12B80F, 32F0A7E9
        -1.8558637485527546e-05, // BEF375CB, DB605373
        2.590730518636337e-05,   // 3EFB2A70, 74BF7AD4
    ];
    const ONE: f64 = 1.0;
    const PIO4: f64 = std::f64::consts::FRAC_PI_4;
    const PIO4LO: f64 = 3.061616997868383e-17;

    let hx = hi(x);
    let ix = hx & 0x7FFF_FFFF; // high word of |x|
    if ix < 0x3E30_0000 {
        // x < 2**-28
        if (x as i32) == 0 {
            // generate inexact
            let low = lo(x);
            if ((ix as u32 | low) | (iy + 1) as u32) == 0 {
                return ONE / fabs(x);
            } else if iy == 1 {
                return x;
            } else {
                // compute -1 / (x+y) carefully
                let w = x + y;
                let z = with_lo(w, 0);
                let v = y - (z - x);
                let a = -ONE / w;
                let t = with_lo(a, 0);
                let s = madd(t, z, ONE);
                return madd(a, madd(t, v, s), t);
            }
        }
    }
    if ix >= 0x3FE59428 {
        // |x| >= 0.6744
        if hx < 0 {
            x = -x;
            y = -y;
        }
        let z = PIO4 - x;
        let w = PIO4LO - y;
        x = z + w;
        y = 0.0;
    }
    let z = x * x;
    let mut w = z * z;
    // Break x^5*(T[1]+x^2*T[2]+...) into
    // x^5(T[1]+x^4*T[3]+...+x^20*T[11]) +
    // x^5(x^2*(T[2]+x^4*T[4]+...+x^22*[T12]))
    let mut r = madd(
        w,
        madd(w, madd(w, madd(w, madd(w, T[11], T[9]), T[7]), T[5]), T[3]),
        T[1],
    );
    let mut v = z * madd(
        w,
        madd(w, madd(w, madd(w, madd(w, T[12], T[10]), T[8]), T[6]), T[4]),
        T[2],
    );
    let mut s = z * x;
    r = madd(z, madd(s, r + v, y), y);
    r = madd(T[0], s, r);
    w = x + r;
    if ix >= 0x3FE59428 {
        v = iy as f64;
        return (1 - ((hx >> 30) & 2)) as f64 * madd(-2.0, x - (w * w / (w + v) - r), v);
    }
    if iy == 1 {
        w
    } else {
        // compute -1.0 / (x+r) accurately
        let z = with_lo(w, 0);
        v = r - (z - x); // z+v = r+x
        let a = -1.0 / w; // a = -1.0/w
        let t = with_lo(a, 0);
        s = madd(t, z, 1.0);
        madd(a, madd(t, v, s), t)
    }
}

// --------------------------------------------------------------------------
// Public functions, in ieee754.cc order.

/// `Math.acos`.
pub fn acos(x: f64) -> f64 {
    const ONE: f64 = 1.0;
    const PI: f64 = std::f64::consts::PI;
    const PIO2_HI: f64 = std::f64::consts::FRAC_PI_2;
    const PIO2_LO: f64 = 6.123233995736766e-17;
    const PS0: f64 = 1.6666666666666666e-01;
    const PS1: f64 = -3.255658186224009e-01;
    const PS2: f64 = 2.0121253213486293e-01;
    const PS3: f64 = -4.005553450067941e-02;
    const PS4: f64 = 7.915349942898145e-04;
    const PS5: f64 = 3.479331075960212e-05;
    const QS1: f64 = -2.403394911734414e+00;
    const QS2: f64 = 2.0209457602335057e+00;
    const QS3: f64 = -6.882839716054533e-01;
    const QS4: f64 = 7.703815055590194e-02;

    let hx = hi(x);
    let ix = hx & 0x7FFF_FFFF;
    if ix >= 0x3FF0_0000 {
        // |x| >= 1
        let lx = lo(x);
        if ((ix - 0x3FF0_0000) as u32 | lx) == 0 {
            // |x|==1
            if hx > 0 {
                return 0.0; // acos(1) = 0
            } else {
                return PI + 2.0 * PIO2_LO; // acos(-1)= pi
            }
        }
        return f64::NAN; // acos(|x|>1) is NaN
    }
    if ix < 0x3FE0_0000 {
        // |x| < 0.5
        if ix <= 0x3C60_0000 {
            return PIO2_HI + PIO2_LO; // if|x|<2**-57
        }
        let z = x * x;
        let p = z * madd(
            z,
            madd(z, madd(z, madd(z, madd(z, PS5, PS4), PS3), PS2), PS1),
            PS0,
        );
        let q = madd(z, madd(z, madd(z, madd(z, QS4, QS3), QS2), QS1), ONE);
        let r = p / q;
        PIO2_HI - (x - madd(-x, r, PIO2_LO))
    } else if hx < 0 {
        // x < -0.5
        let z = (ONE + x) * 0.5;
        let p = z * madd(
            z,
            madd(z, madd(z, madd(z, madd(z, PS5, PS4), PS3), PS2), PS1),
            PS0,
        );
        let q = madd(z, madd(z, madd(z, madd(z, QS4, QS3), QS2), QS1), ONE);
        let s = z.sqrt();
        let r = p / q;
        let w = madd(r, s, -PIO2_LO);
        madd(-2.0, s + w, PI)
    } else {
        // x > 0.5
        let z = (ONE - x) * 0.5;
        let s = z.sqrt();
        let df = with_lo(s, 0);
        let c = madd(-df, df, z) / (s + df);
        let p = z * madd(
            z,
            madd(z, madd(z, madd(z, madd(z, PS5, PS4), PS3), PS2), PS1),
            PS0,
        );
        let q = madd(z, madd(z, madd(z, madd(z, QS4, QS3), QS2), QS1), ONE);
        let r = p / q;
        let w = madd(r, s, c);
        2.0 * (df + w)
    }
}

/// `Math.acosh`.
pub fn acosh(x: f64) -> f64 {
    const ONE: f64 = 1.0;
    const LN2: f64 = std::f64::consts::LN_2;
    let hx = hi(x);
    let lx = lo(x);
    if hx < 0x3FF0_0000 {
        // x < 1
        f64::NAN
    } else if hx >= 0x41B0_0000 {
        // x > 2**28
        if hx >= 0x7FF0_0000 {
            // x is inf of NaN
            x + x
        } else {
            log(x) + LN2 // acosh(huge)=log(2x)
        }
    } else if ((hx - 0x3FF0_0000) as u32 | lx) == 0 {
        0.0 // acosh(1) = 0
    } else if hx > 0x4000_0000 {
        // 2**28 > x > 2
        let t = x * x;
        log(madd(2.0, x, -(ONE / (x + (t - ONE).sqrt()))))
    } else {
        // 1<x<2
        let t = x - ONE;
        log1p(t + madd(2.0, t, t * t).sqrt())
    }
}

/// `Math.asin`.
pub fn asin(x: f64) -> f64 {
    const ONE: f64 = 1.0;
    const HUGE: f64 = 1.000e+300;
    const PIO2_HI: f64 = std::f64::consts::FRAC_PI_2;
    const PIO2_LO: f64 = 6.123233995736766e-17;
    const PIO4_HI: f64 = std::f64::consts::FRAC_PI_4;
    const PS0: f64 = 1.6666666666666666e-01;
    const PS1: f64 = -3.255658186224009e-01;
    const PS2: f64 = 2.0121253213486293e-01;
    const PS3: f64 = -4.005553450067941e-02;
    const PS4: f64 = 7.915349942898145e-04;
    const PS5: f64 = 3.479331075960212e-05;
    const QS1: f64 = -2.403394911734414e+00;
    const QS2: f64 = 2.0209457602335057e+00;
    const QS3: f64 = -6.882839716054533e-01;
    const QS4: f64 = 7.703815055590194e-02;

    let mut t = 0.0;
    let hx = hi(x);
    let ix = hx & 0x7FFF_FFFF;
    if ix >= 0x3FF0_0000 {
        // |x|>= 1
        let lx = lo(x);
        if ((ix - 0x3FF0_0000) as u32 | lx) == 0 {
            // asin(1)=+-pi/2 with inexact
            return madd(x, PIO2_HI, x * PIO2_LO);
        }
        return f64::NAN; // asin(|x|>1) is NaN
    } else if ix < 0x3FE0_0000 {
        // |x|<0.5
        if ix < 0x3E40_0000 {
            // if |x| < 2**-27
            if HUGE + x > ONE {
                return x; // return x with inexact if x!=0
            }
        } else {
            t = x * x;
        }
        let p = t * madd(
            t,
            madd(t, madd(t, madd(t, madd(t, PS5, PS4), PS3), PS2), PS1),
            PS0,
        );
        let q = madd(t, madd(t, madd(t, madd(t, QS4, QS3), QS2), QS1), ONE);
        let w = p / q;
        return madd(x, w, x);
    }
    // 1> |x|>= 0.5
    let mut w = ONE - fabs(x);
    t = w * 0.5;
    let mut p = t * madd(
        t,
        madd(t, madd(t, madd(t, madd(t, PS5, PS4), PS3), PS2), PS1),
        PS0,
    );
    let mut q = madd(t, madd(t, madd(t, madd(t, QS4, QS3), QS2), QS1), ONE);
    let s = t.sqrt();
    if ix >= 0x3FEF3333 {
        // if |x| > 0.975
        w = p / q;
        t = PIO2_HI - madd(2.0, madd(s, w, s), -PIO2_LO);
    } else {
        w = with_lo(s, 0);
        let c = madd(-w, w, t) / (s + w);
        let r = p / q;
        p = madd(2.0 * s, r, -madd(-2.0, c, PIO2_LO));
        q = madd(-2.0, w, PIO4_HI);
        t = PIO4_HI - (p - q);
    }
    if hx > 0 { t } else { -t }
}

/// `Math.asinh`.
pub fn asinh(x: f64) -> f64 {
    const ONE: f64 = 1.0;
    const LN2: f64 = std::f64::consts::LN_2;
    const HUGE: f64 = 1.0e+300;
    let hx = hi(x);
    let ix = hx & 0x7FFF_FFFF;
    if ix >= 0x7FF0_0000 {
        return x + x; // x is inf or NaN
    }
    if ix < 0x3E30_0000 {
        // |x|<2**-28
        if HUGE + x > ONE {
            return x; // return x inexact except 0
        }
    }
    let w = if ix > 0x41B0_0000 {
        // |x| > 2**28
        log(fabs(x)) + LN2
    } else if ix > 0x4000_0000 {
        // 2**28 > |x| > 2.0
        let t = fabs(x);
        log(madd(2.0, t, ONE / (madd(x, x, ONE).sqrt() + t)))
    } else {
        // 2.0 > |x| > 2**-28
        let t = x * x;
        log1p(fabs(x) + t / (ONE + (ONE + t).sqrt()))
    };
    if hx > 0 { w } else { -w }
}

/// `Math.atan`.
pub fn atan(mut x: f64) -> f64 {
    static ATANHI: [f64; 4] = [
        4.636476090008061e-01,       // atan(0.5)hi 0x3FDDAC67, 0x0561BB4F
        std::f64::consts::FRAC_PI_4, // atan(1.0)hi 0x3FE921FB, 0x54442D18
        9.82793723247329e-01,        // atan(1.5)hi 0x3FEF730B, 0xD281F69B
        std::f64::consts::FRAC_PI_2, // atan(inf)hi 0x3FF921FB, 0x54442D18
    ];
    static ATANLO: [f64; 4] = [
        2.2698777452961687e-17, // atan(0.5)lo 0x3C7A2B7F, 0x222F65E2
        3.061616997868383e-17,  // atan(1.0)lo 0x3C81A626, 0x33145C07
        1.3903311031230998e-17, // atan(1.5)lo 0x3C700788, 0x7AF0CBBD
        6.123233995736766e-17,  // atan(inf)lo 0x3C91A626, 0x33145C07
    ];
    static AT: [f64; 11] = [
        3.333333333333293e-01,   // 0x3FD55555, 0x5555550D
        -1.9999999999876483e-01, // 0xBFC99999, 0x9998EBC4
        1.4285714272503466e-01,  // 0x3FC24924, 0x920083FF
        -1.1111110405462356e-01, // 0xBFBC71C6, 0xFE231671
        9.090887133436507e-02,   // 0x3FB745CD, 0xC54C206E
        -7.69187620504483e-02,   // 0xBFB3B0F2, 0xAF749A6D
        6.661073137387531e-02,   // 0x3FB10D66, 0xA0D03D51
        -5.8335701337905735e-02, // 0xBFADDE2D, 0x52DEFD9A
        4.9768779946159324e-02,  // 0x3FA97B4B, 0x24760DEB
        -3.6531572744216916e-02, // 0xBFA2B444, 0x2C6A6C2F
        1.6285820115365782e-02,  // 0x3F90AD3A, 0xE322DA11
    ];
    const ONE: f64 = 1.0;
    const HUGE: f64 = 1.0e300;

    let hx = hi(x);
    let ix = hx & 0x7FFF_FFFF;
    let id: i32;
    if ix >= 0x4410_0000 {
        // if |x| >= 2^66
        let low = lo(x);
        if ix > 0x7FF0_0000 || (ix == 0x7FF0_0000 && (low != 0)) {
            return x + x; // NaN
        }
        if hx > 0 {
            return ATANHI[3] + ATANLO[3];
        } else {
            return -ATANHI[3] - ATANLO[3];
        }
    }
    if ix < 0x3FDC_0000 {
        // |x| < 0.4375
        if ix < 0x3E40_0000 {
            // |x| < 2^-27
            if HUGE + x > ONE {
                return x; // raise inexact
            }
        }
        id = -1;
    } else {
        x = fabs(x);
        if ix < 0x3FF3_0000 {
            // |x| < 1.1875
            if ix < 0x3FE6_0000 {
                // 7/16 <=|x|<11/16
                id = 0;
                x = madd(2.0, x, -ONE) / (2.0 + x);
            } else {
                // 11/16<=|x|< 19/16
                id = 1;
                x = (x - ONE) / (x + ONE);
            }
        } else if ix < 0x4003_8000 {
            // |x| < 2.4375
            id = 2;
            x = (x - 1.5) / madd(1.5, x, ONE);
        } else {
            // 2.4375 <= |x| < 2^66
            id = 3;
            x = -1.0 / x;
        }
    }
    // end of argument reduction
    let mut z = x * x;
    let w = z * z;
    // break sum from i=0 to 10 aT[i]z**(i+1) into odd and even poly
    let s1 = z * madd(
        w,
        madd(
            w,
            madd(w, madd(w, madd(w, AT[10], AT[8]), AT[6]), AT[4]),
            AT[2],
        ),
        AT[0],
    );
    let s2 = w * madd(
        w,
        madd(w, madd(w, madd(w, AT[9], AT[7]), AT[5]), AT[3]),
        AT[1],
    );
    if id < 0 {
        madd(-x, s1 + s2, x)
    } else {
        z = ATANHI[id as usize] - (madd(x, s1 + s2, -ATANLO[id as usize]) - x);
        if hx < 0 { -z } else { z }
    }
}

/// `Math.atan2(y, x)`.
pub fn atan2(y: f64, x: f64) -> f64 {
    const TINY: f64 = 1.0e-300;
    const ZERO: f64 = 0.0;
    const PI_O_4: f64 = std::f64::consts::FRAC_PI_4; // 0x3FE921FB, 0x54442D18
    const PI_O_2: f64 = std::f64::consts::FRAC_PI_2; // 0x3FF921FB, 0x54442D18
    const PI: f64 = std::f64::consts::PI; // 0x400921FB, 0x54442D18
    const PI_LO: f64 = 1.2246467991473532e-16; // 0x3CA1A626, 0x33145C07

    let hx = hi(x);
    let lx = lo(x);
    let ix = hx & 0x7FFF_FFFF;
    let hy = hi(y);
    let ly = lo(y);
    let iy = hy & 0x7FFF_FFFF;
    if (ix as u32 | ((lx | (lx as i32).wrapping_neg() as u32) >> 31)) > 0x7FF0_0000
        || (iy as u32 | ((ly | (ly as i32).wrapping_neg() as u32) >> 31)) > 0x7FF0_0000
    {
        // x or y is NaN
        return x + y;
    }
    if (hx.wrapping_sub(0x3FF0_0000) as u32 | lx) == 0 {
        return atan(y); // x=1.0
    }
    let mut m = ((hy >> 31) & 1) | ((hx >> 30) & 2); // 2*sign(x)+sign(y)

    // when y = 0
    if (iy as u32 | ly) == 0 {
        match m {
            0 | 1 => return y,      // atan(+-0,+anything)=+-0
            2 => return PI + TINY,  // atan(+0,-anything) = pi
            _ => return -PI - TINY, // atan(-0,-anything) =-pi
        }
    }
    // when x = 0
    if (ix as u32 | lx) == 0 {
        return if hy < 0 {
            -PI_O_2 - TINY
        } else {
            PI_O_2 + TINY
        };
    }

    // when x is INF
    if ix == 0x7FF0_0000 {
        if iy == 0x7FF0_0000 {
            match m {
                0 => return PI_O_4 + TINY,        // atan(+INF,+INF)
                1 => return -PI_O_4 - TINY,       // atan(-INF,+INF)
                2 => return 3.0 * PI_O_4 + TINY,  // atan(+INF,-INF)
                _ => return -3.0 * PI_O_4 - TINY, // atan(-INF,-INF)
            }
        } else {
            match m {
                0 => return ZERO,       // atan(+...,+INF)
                1 => return -ZERO,      // atan(-...,+INF)
                2 => return PI + TINY,  // atan(+...,-INF)
                _ => return -PI - TINY, // atan(-...,-INF)
            }
        }
    }
    // when y is INF
    if iy == 0x7FF0_0000 {
        return if hy < 0 {
            -PI_O_2 - TINY
        } else {
            PI_O_2 + TINY
        };
    }

    // compute y/x
    let k = (iy - ix) >> 20;
    let z;
    if k > 60 {
        // |y/x| >  2**60
        z = PI_O_2 + 0.5 * PI_LO;
        m &= 1;
    } else if hx < 0 && k < -60 {
        z = 0.0; // 0 > |y|/x > -2**-60
    } else {
        z = atan(fabs(y / x)); // safe to do y/x
    }
    match m {
        0 => z,                // atan(+,+)
        1 => -z,               // atan(-,+)
        2 => PI - (z - PI_LO), // atan(+,-)
        _ => (z - PI_LO) - PI, // atan(-,-)
    }
}

/// `Math.cos`.
pub fn cos(x: f64) -> f64 {
    let mut y = [0.0f64; 2];
    let z = 0.0;
    let ix = hi(x) & 0x7FFF_FFFF;
    if ix <= 0x3FE921FB {
        // |x| ~< pi/4
        kernel_cos(x, z)
    } else if ix >= 0x7FF0_0000 {
        // cos(Inf or NaN) is NaN
        nan_of(x)
    } else {
        // argument reduction needed
        let n = ieee754_rem_pio2(x, &mut y);
        match n & 3 {
            0 => kernel_cos(y[0], y[1]),
            1 => -kernel_sin(y[0], y[1], 1),
            2 => -kernel_cos(y[0], y[1]),
            _ => kernel_sin(y[0], y[1], 1),
        }
    }
}

/// `Math.exp`: fdlibm's `e_exp.c` as revised in FreeBSD msun, with V8's
/// exact `exp(1) == E`.
pub fn exp(x: f64) -> f64 {
    const ONE: f64 = 1.0;
    const HALF: [f64; 2] = [0.5, -0.5];
    const O_THRESHOLD: f64 = 7.09782712893384e+02; // 0x40862E42 FEFA39EF
    const U_THRESHOLD: f64 = -7.451332191019411e+02; // 0xC0874910 D52D3051
    const LN2_HI: [f64; 2] = [6.931471803691238e-01, -6.931471803691238e-01];
    const LN2_LO: [f64; 2] = [1.9082149292705877e-10, -1.9082149292705877e-10];
    const INV_LN2: f64 = std::f64::consts::LOG2_E; // 0x3FF71547 652B82FE
    const P1: f64 = 1.6666666666666602e-01; // 0x3FC55555 5555553E
    const P2: f64 = -2.7777777777015593e-03; // 0xBF66C16C 16BEBD93
    const P3: f64 = 6.613756321437934e-05; // 0x3F11566A AF25DE2C
    const P4: f64 = -1.6533902205465252e-06; // 0xBEBBBD41 C5D26BF1
    const P5: f64 = 4.1381367970572385e-08; // 0x3E663769 72BEA4D0
    const E: f64 = std::f64::consts::E; // 0x4005BF0A 8B145769
    const HUGE: f64 = 1.0e+300;
    const TWOM1000: f64 = 9.332636185032189e-302; // 2**-1000
    const TWO1023: f64 = 8.98846567431158e+307; // 2**1023

    let mut x = x;
    let mut hi_ = 0.0;
    let mut lo_ = 0.0;
    let mut k: i32 = 0;
    let mut hx = hi(x) as u32;
    let xsb = ((hx >> 31) & 1) as usize; // sign bit of x
    hx &= 0x7FFF_FFFF; // high word of |x|

    // filter out non-finite argument
    if hx >= 0x4086_2E42 {
        // if |x|>=709.78...
        if hx >= 0x7FF0_0000 {
            let lx = lo(x);
            if ((hx & 0xF_FFFF) | lx) != 0 {
                return x + x; // NaN
            } else {
                return if xsb == 0 { x } else { 0.0 }; // exp(+-inf)={inf,0}
            }
        }
        if x > O_THRESHOLD {
            return HUGE * HUGE; // overflow
        }
        if x < U_THRESHOLD {
            return TWOM1000 * TWOM1000; // underflow
        }
    }

    // argument reduction
    if hx > 0x3FD6_2E42 {
        // if  |x| > 0.5 ln2
        if hx < 0x3FF0_A2B2 {
            // and |x| < 1.5 ln2
            // TODO(rtoy): We special case exp(1) here to return the correct
            // value of E, as the computation below would get the last bit
            // wrong. We should probably fix the algorithm instead.
            if x == 1.0 {
                return E;
            }
            hi_ = x - LN2_HI[xsb];
            lo_ = LN2_LO[xsb];
            k = 1 - xsb as i32 - xsb as i32;
        } else {
            k = madd(INV_LN2, x, HALF[xsb]) as i32;
            let t = k as f64;
            hi_ = madd(-t, LN2_HI[0], x); // t*ln2HI is exact here
            lo_ = t * LN2_LO[0];
        }
        x = hi_ - lo_;
    } else if hx < 0x3E30_0000 {
        // when |x|<2**-28
        if HUGE + x > ONE {
            return ONE + x; // trigger inexact
        }
    } else {
        k = 0;
    }

    // x is now in primary range
    let t = x * x;
    let twopk = if k >= -1021 {
        from_words(0x3FF0_0000u32.wrapping_add((k as u32) << 20), 0)
    } else {
        from_words(0x3FF0_0000u32.wrapping_add(((k + 1000) as u32) << 20), 0)
    };
    let c = madd(
        -t,
        madd(t, madd(t, madd(t, madd(t, P5, P4), P3), P2), P1),
        x,
    );
    if k == 0 {
        return ONE - ((x * c) / (c - 2.0) - x);
    }
    let y = ONE - ((lo_ - (x * c) / (2.0 - c)) - hi_);
    if k >= -1021 {
        if k == 1024 {
            return y * 2.0 * TWO1023;
        }
        y * twopk
    } else {
        y * twopk * TWOM1000
    }
}

/// `Math.atanh`.
pub fn atanh(x: f64) -> f64 {
    const ONE: f64 = 1.0;
    const HUGE: f64 = 1e300;
    const ZERO: f64 = 0.0;
    let mut x = x;
    let hx = hi(x);
    let lx = lo(x);
    let ix = hx & 0x7FFF_FFFF;
    if (ix as u32 | ((lx | (lx as i32).wrapping_neg() as u32) >> 31)) > 0x3FF0_0000 {
        // |x|>1
        return f64::NAN;
    }
    if ix == 0x3FF0_0000 {
        return if x > 0.0 {
            f64::INFINITY
        } else {
            f64::NEG_INFINITY
        };
    }
    if ix < 0x3E30_0000 && (HUGE + x) > ZERO {
        return x; // x<2**-28
    }
    x = with_hi(x, ix as u32);
    let t = if ix < 0x3FE0_0000 {
        // x < 0.5
        let t2 = x + x;
        0.5 * log1p(t2 + t2 * x / (ONE - x))
    } else {
        0.5 * log1p((x + x) / (ONE - x))
    };
    if hx >= 0 { t } else { -t }
}

/// `Math.log`.
pub fn log(x: f64) -> f64 {
    const LN2_HI: f64 = 6.931471803691238e-01; // 3fe62e42 fee00000
    const LN2_LO: f64 = 1.9082149292705877e-10; // 3dea39ef 35793c76
    const TWO54: f64 = 1.8014398509481984e+16; // 43500000 00000000
    const LG1: f64 = 6.666666666666735e-01; // 3FE55555 55555593
    const LG2: f64 = 3.999999999940942e-01; // 3FD99999 9997FA04
    const LG3: f64 = 2.857142874366239e-01; // 3FD24924 94229359
    const LG4: f64 = 2.2222198432149784e-01; // 3FCC71C5 1D8E78AF
    const LG5: f64 = 1.818357216161805e-01; // 3FC74664 96CB03DE
    const LG6: f64 = 1.5313837699209373e-01; // 3FC39A09 D078C69F
    const LG7: f64 = 1.4798198605116586e-01; // 3FC2F112 DF3E5244
    const ZERO: f64 = 0.0;

    let mut x = x;
    let mut hx = hi(x);
    let lx = lo(x);
    let mut k: i32 = 0;
    if hx < 0x0010_0000 {
        // x < 2**-1022
        if ((hx & 0x7FFF_FFFF) as u32 | lx) == 0 {
            return f64::NEG_INFINITY; // log(+-0)=-inf
        }
        if hx < 0 {
            return f64::NAN; // log(-#) = NaN
        }
        k -= 54;
        x *= TWO54; // subnormal number, scale up x
        hx = hi(x);
    }
    if hx >= 0x7FF0_0000 {
        return x + x;
    }
    k += (hx >> 20) - 1023;
    hx &= 0x000F_FFFF;
    let mut i = (hx + 0x95F64) & 0x10_0000;
    x = with_hi(x, (hx | (i ^ 0x3FF0_0000)) as u32); // normalize x or x/2
    k += i >> 20;
    let f = x - 1.0;
    if (0x000F_FFFF & (2 + hx)) < 3 {
        // -2**-20 <= f < 2**-20
        if f == ZERO {
            if k == 0 {
                return ZERO;
            } else {
                let dk = k as f64;
                return madd(dk, LN2_HI, dk * LN2_LO);
            }
        }
        let r = (f * f) * madd(-0.3333333333333333, f, 0.5);
        if k == 0 {
            return f - r;
        } else {
            let dk = k as f64;
            return madd(dk, LN2_HI, -(madd(-dk, LN2_LO, r) - f));
        }
    }
    let s = f / (2.0 + f);
    let dk = k as f64;
    let z = s * s;
    i = hx - 0x6147A;
    let w = z * z;
    let j = 0x6B851 - hx;
    let t1 = w * madd(w, madd(w, LG6, LG4), LG2);
    let t2 = z * madd(w, madd(w, madd(w, LG7, LG5), LG3), LG1);
    i |= j;
    let r = t2 + t1;
    if i > 0 {
        let hfsq = 0.5 * f * f;
        if k == 0 {
            f - madd(-s, hfsq + r, hfsq)
        } else {
            madd(dk, LN2_HI, -((hfsq - madd(s, hfsq + r, dk * LN2_LO)) - f))
        }
    } else if k == 0 {
        madd(-s, f - r, f)
    } else {
        madd(dk, LN2_HI, -(madd(s, f - r, -(dk * LN2_LO)) - f))
    }
}

/// `Math.log1p`.
pub fn log1p(x: f64) -> f64 {
    const LN2_HI: f64 = 6.931471803691238e-01; // 3fe62e42 fee00000
    const LN2_LO: f64 = 1.9082149292705877e-10; // 3dea39ef 35793c76
    const TWO54: f64 = 1.8014398509481984e+16; // 43500000 00000000
    const LP1: f64 = 6.666666666666735e-01; // 3FE55555 55555593
    const LP2: f64 = 3.999999999940942e-01; // 3FD99999 9997FA04
    const LP3: f64 = 2.857142874366239e-01; // 3FD24924 94229359
    const LP4: f64 = 2.2222198432149784e-01; // 3FCC71C5 1D8E78AF
    const LP5: f64 = 1.818357216161805e-01; // 3FC74664 96CB03DE
    const LP6: f64 = 1.5313837699209373e-01; // 3FC39A09 D078C69F
    const LP7: f64 = 1.4798198605116586e-01; // 3FC2F112 DF3E5244
    const ZERO: f64 = 0.0;

    let mut f = 0.0;
    let mut c = 0.0;
    let mut hu: i32 = 0;
    let hx = hi(x);
    let ax = hx & 0x7FFF_FFFF;

    let mut k: i32 = 1;
    if hx < 0x3FDA827A {
        // 1+x < sqrt(2)+
        if ax >= 0x3FF0_0000 {
            // x <= -1.0
            if x == -1.0 {
                return f64::NEG_INFINITY; // log1p(-1)=+inf
            } else {
                return f64::NAN; // log1p(x<-1)=NaN
            }
        }
        if ax < 0x3E20_0000 {
            // |x| < 2**-29
            if TWO54 + x > ZERO // raise inexact
                && ax < 0x3C90_0000
            {
                // |x| < 2**-54
                return x;
            } else {
                return madd(-(x * x), 0.5, x);
            }
        }
        if hx > 0 || hx <= 0xBFD2BEC4u32 as i32 {
            k = 0;
            f = x;
            hu = 1;
        } // sqrt(2)/2- <= 1+x < sqrt(2)+
    }
    if hx >= 0x7FF0_0000 {
        return x + x;
    }
    if k != 0 {
        let mut u;
        if hx < 0x4340_0000 {
            u = 1.0 + x;
            hu = hi(u);
            k = (hu >> 20) - 1023;
            c = if k > 0 { 1.0 - (u - x) } else { x - (u - 1.0) }; // correction term
            c /= u;
        } else {
            u = x;
            hu = hi(u);
            k = (hu >> 20) - 1023;
            c = 0.0;
        }
        hu &= 0x000F_FFFF;
        // The approximation to sqrt(2) used in thresholds is not
        // critical.  However, the ones used above must give less
        // strict bounds than the one here so that the k==0 case is
        // never reached from here, since here we have committed to
        // using the correction term but don't use it if k==0.
        if hu < 0x6A09E {
            // u ~< sqrt(2)
            u = with_hi(u, (hu | 0x3FF0_0000) as u32); // normalize u
        } else {
            k += 1;
            u = with_hi(u, (hu | 0x3FE0_0000) as u32); // normalize u/2
            hu = (0x0010_0000 - hu) >> 2;
        }
        f = u - 1.0;
    }
    let hfsq = 0.5 * f * f;
    if hu == 0 {
        // |f| < 2**-20
        if f == ZERO {
            if k == 0 {
                return ZERO;
            } else {
                c = madd(k as f64, LN2_LO, c);
                return madd(k as f64, LN2_HI, c);
            }
        }
        let r = hfsq * madd(-0.6666666666666666, f, 1.0);
        if k == 0 {
            return f - r;
        } else {
            return madd(k as f64, LN2_HI, -((r - madd(k as f64, LN2_LO, c)) - f));
        }
    }
    let s = f / (2.0 + f);
    let z = s * s;
    let r = z * madd(
        z,
        madd(
            z,
            madd(z, madd(z, madd(z, madd(z, LP7, LP6), LP5), LP4), LP3),
            LP2,
        ),
        LP1,
    );
    if k == 0 {
        f - madd(-s, hfsq + r, hfsq)
    } else {
        madd(
            k as f64,
            LN2_HI,
            -((hfsq - madd(s, hfsq + r, madd(k as f64, LN2_LO, c))) - f),
        )
    }
}

// k_log1p(f): the log1p(f) kernel shared by log2 and log10 in FreeBSD msun.
const LG1: f64 = 6.666666666666735e-01; // 3FE55555 55555593
const LG2: f64 = 3.999999999940942e-01; // 3FD99999 9997FA04
const LG3: f64 = 2.857142874366239e-01; // 3FD24924 94229359
const LG4: f64 = 2.2222198432149784e-01; // 3FCC71C5 1D8E78AF
const LG5: f64 = 1.818357216161805e-01; // 3FC74664 96CB03DE
const LG6: f64 = 1.5313837699209373e-01; // 3FC39A09 D078C69F
const LG7: f64 = 1.4798198605116586e-01; // 3FC2F112 DF3E5244

#[inline(always)]
fn k_log1p(f: f64) -> f64 {
    let s = f / (2.0 + f);
    let z = s * s;
    let w = z * z;
    let t1 = w * madd(w, madd(w, LG6, LG4), LG2);
    let t2 = z * madd(w, madd(w, madd(w, LG7, LG5), LG3), LG1);
    let r = t2 + t1;
    let hfsq = 0.5 * f * f;
    s * (hfsq + r)
}

/// `Math.log2` (FreeBSD msun `e_log2.c`).
pub fn log2(x: f64) -> f64 {
    const TWO54: f64 = 1.8014398509481984e+16; // 0x43500000, 0x00000000
    const IVLN2HI: f64 = 1.4426950407214463e+00; // 0x3ff71547, 0x65200000
    const IVLN2LO: f64 = 1.6751713164886512e-10; // 0x3de705fc, 0x2eefa200

    let mut x = x;
    let mut hx = hi(x);
    let lx = lo(x);
    let mut k: i32 = 0;
    if hx < 0x0010_0000 {
        // x < 2**-1022
        if ((hx & 0x7FFF_FFFF) as u32 | lx) == 0 {
            return f64::NEG_INFINITY; // log(+-0)=-inf
        }
        if hx < 0 {
            return f64::NAN; // log(-#) = NaN
        }
        k -= 54;
        x *= TWO54; // subnormal number, scale up x
        hx = hi(x);
    }
    if hx >= 0x7FF0_0000 {
        return x + x;
    }
    if hx == 0x3FF0_0000 && lx == 0 {
        return 0.0; // log(1) = +0
    }
    k += (hx >> 20) - 1023;
    hx &= 0x000F_FFFF;
    let i = (hx + 0x95F64) & 0x10_0000;
    x = with_hi(x, (hx | (i ^ 0x3FF0_0000)) as u32); // normalize x or x/2
    k += i >> 20;
    let y = k as f64;
    let f = x - 1.0;
    let hfsq = 0.5 * f * f;
    let r = k_log1p(f);

    let mut hi_ = f - hfsq;
    hi_ = with_lo(hi_, 0);
    let lo_ = (f - hi_) - hfsq + r;
    let mut val_hi = hi_ * IVLN2HI;
    let mut val_lo = madd(lo_ + hi_, IVLN2LO, lo_ * IVLN2HI);

    // spadd(val_hi, val_lo, y), except for not using double_t:
    let w = y + val_hi;
    val_lo += (y - w) + val_hi;
    val_hi = w;

    val_lo + val_hi
}

/// `Math.log10` (FreeBSD msun `e_log10.c` as kept by V8).
pub fn log10(x: f64) -> f64 {
    const TWO54: f64 = 1.8014398509481984e+16; // 0x43500000, 0x00000000
    const IVLN10: f64 = std::f64::consts::LOG10_E;
    const LOG10_2HI: f64 = 3.0102999566361177e-01; // 0x3FD34413509F6000
    const LOG10_2LO: f64 = 3.694239077158931e-13; // 0x3D59FEF311F12B36

    let mut x = x;
    let mut hx = hi(x);
    let mut lx = lo(x);
    let mut k: i32 = 0;
    if hx < 0x0010_0000 {
        // x < 2**-1022
        if ((hx & 0x7FFF_FFFF) as u32 | lx) == 0 {
            return f64::NEG_INFINITY; // log(+-0)=-inf  [fdlibm return -inf]
        }
        if hx < 0 {
            return f64::NAN; // log(-#) = NaN
        }
        k -= 54;
        x *= TWO54; // subnormal number, scale up x
        hx = hi(x);
        lx = lo(x);
    }
    if hx >= 0x7FF0_0000 {
        return x + x;
    }
    if hx == 0x3FF0_0000 && lx == 0 {
        return 0.0; // log(1) = +0
    }
    k += (hx >> 20) - 1023;

    let i = ((k as u32 & 0x8000_0000) >> 31) as i32;
    hx = (hx & 0x000F_FFFF) | ((0x3FF - i) << 20);
    let y = (k + i) as f64;
    x = with_hi(x, hx as u32);
    x = with_lo(x, lx);

    let z = madd(y, LOG10_2LO, IVLN10 * log(x));
    madd(y, LOG10_2HI, z)
}

/// `Math.expm1`.
pub fn expm1(x: f64) -> f64 {
    const ONE: f64 = 1.0;
    const TINY: f64 = 1.0e-300;
    const O_THRESHOLD: f64 = 7.09782712893384e+02; // 0x40862E42 FEFA39EF
    const LN2_HI: f64 = 6.931471803691238e-01; // 0x3fe62e42 fee00000
    const LN2_LO: f64 = 1.9082149292705877e-10; // 0x3dea39ef 35793c76
    const INVLN2: f64 = std::f64::consts::LOG2_E; // 0x3ff71547 652b82fe
    // Scaled Q's: Qn_here = 2**n * Qn_above, for R(2*z) where z = hxs = x*x/2:
    const Q1: f64 = -3.333333333333313e-02; // BFA11111 111110F4
    const Q2: f64 = 1.5873015872548146e-03; // 3F5A01A0 19FE5585
    const Q3: f64 = -7.93650757867488e-05; // BF14CE19 9EAADBB7
    const Q4: f64 = 4.008217827329362e-06; // 3ED0CFCA 86E65239
    const Q5: f64 = -2.0109921818362437e-07; // BE8AFDB7 6E09C32D
    const HUGE: f64 = 1.0e+300;

    let mut x = x;
    let mut c = 0.0;
    let k: i32;
    let mut hx = hi(x) as u32;
    let xsb = hx & 0x8000_0000; // sign bit of x
    hx &= 0x7FFF_FFFF; // high word of |x|

    // filter out huge and non-finite argument
    if hx >= 0x4043687A {
        // if |x|>=56*ln2
        if hx >= 0x4086_2E42 {
            // if |x|>=709.78...
            if hx >= 0x7FF0_0000 {
                let low = lo(x);
                if ((hx & 0xF_FFFF) | low) != 0 {
                    return x + x; // NaN
                } else {
                    return if xsb == 0 { x } else { -1.0 }; // exp(+-inf)={inf,-1}
                }
            }
            if x > O_THRESHOLD {
                return HUGE * HUGE; // overflow
            }
        }
        if xsb != 0 {
            // x < -56*ln2, return -1.0 with inexact
            if x + TINY < 0.0 {
                // raise inexact
                return TINY - ONE; // return -1
            }
        }
    }

    // argument reduction
    if hx > 0x3FD6_2E42 {
        // if  |x| > 0.5 ln2
        let hi_;
        let lo_;
        if hx < 0x3FF0_A2B2 {
            // and |x| < 1.5 ln2
            if xsb == 0 {
                hi_ = x - LN2_HI;
                lo_ = LN2_LO;
                k = 1;
            } else {
                hi_ = x + LN2_HI;
                lo_ = -LN2_LO;
                k = -1;
            }
        } else {
            k = madd(INVLN2, x, if xsb == 0 { 0.5 } else { -0.5 }) as i32;
            let t = k as f64;
            hi_ = madd(-t, LN2_HI, x); // t*ln2_hi is exact here
            lo_ = t * LN2_LO;
        }
        x = hi_ - lo_;
        c = (hi_ - x) - lo_;
    } else if hx < 0x3C90_0000 {
        // when |x|<2**-54, return x
        let t = HUGE + x; // return x with inexact flags when x!=0
        return x - (t - (HUGE + x));
    } else {
        k = 0;
    }

    // x is now in primary range
    let hfx = 0.5 * x;
    let hxs = x * hfx;
    let r1 = madd(
        hxs,
        madd(hxs, madd(hxs, madd(hxs, madd(hxs, Q5, Q4), Q3), Q2), Q1),
        ONE,
    );
    let mut t = madd(-r1, hfx, 3.0);
    let mut e = hxs * ((r1 - t) / madd(-x, t, 6.0));
    let mut y;
    if k == 0 {
        return x - madd(x, e, -hxs); // c is 0
    } else {
        let twopk = from_words(0x3FF0_0000u32.wrapping_add((k as u32) << 20), 0); // add k to y's exponent
        e = madd(x, e - c, -c);
        e -= hxs;
        if k == -1 {
            return madd(0.5, x - e, -0.5);
        }
        if k == 1 {
            if x < -0.25 {
                return -2.0 * (e - (x + 0.5));
            } else {
                return madd(2.0, x - e, ONE);
            }
        }
        if k <= -2 || k > 56 {
            // suffice to return exp(x)-1
            y = ONE - (e - x);
            // Bug fix for 1024 case
            if k == 1024 {
                y = y * 2.0 * 8.98846567431158e+307;
            } else {
                y *= twopk;
            }
            return y - ONE;
        }
        t = ONE;
        if k < 20 {
            t = with_hi(t, (0x3FF0_0000 - (0x20_0000 >> k)) as u32); // t=1-2^-k
            y = t - (e - x);
            y *= twopk;
        } else {
            t = with_hi(t, ((0x3FF - k) << 20) as u32); // 2^-k
            y = x - (e + t);
            y += ONE;
            y *= twopk;
        }
    }
    y
}

/// `Math.cbrt` (FreeBSD msun `s_cbrt.c` as kept by V8).
pub fn cbrt(x: f64) -> f64 {
    const B1: u32 = 715094163; // B1 = (1023-1023/3-0.03306235651)*2**20
    const B2: u32 = 696219795; // B2 = (1023-1023/3-54/3-0.03306235651)*2**20
    // |1/cbrt(x) - p(x)| < 2**-23.5 (~[-7.93e-8, 7.929e-8]).
    const P0: f64 = 1.87595182427177; // 0x3ffe03e6, 0x0f61e692
    const P1: f64 = -1.8849797954337717; // 0xbffe28e0, 0x92f02420
    const P2: f64 = 1.6214297201053545; // 0x3ff9f160, 0x4a49d6c2
    const P3: f64 = -0.758397934778766; // 0xbfe844cb, 0xbee751d9
    const P4: f64 = 0.14599619288661245; // 0x3fc2b000, 0xd4e4edd7

    let mut hx = hi(x);
    let low = lo(x);
    let sign = hx as u32 & 0x8000_0000; // sign= sign(x)
    hx ^= sign as i32;
    if hx >= 0x7FF0_0000 {
        return x + x; // cbrt(NaN,INF) is itself
    }

    // Rough cbrt to 5 bits.
    let mut t;
    if hx < 0x0010_0000 {
        // zero or subnormal?
        if (hx as u32 | low) == 0 {
            return x; // cbrt(0) is itself
        }
        t = with_hi(0.0, 0x4350_0000); // set t= 2**54
        t *= x;
        let high = hi(t) as u32;
        t = from_words(sign | ((high & 0x7FFF_FFFF) / 3 + B2), 0);
    } else {
        t = from_words(sign | (hx as u32 / 3 + B1), 0);
    }

    // New cbrt to 23 bits.
    let mut r = (t * t) * (t / x);
    t *= madd((r * r) * r, madd(r, P4, P3), madd(r, madd(r, P2, P1), P0));

    // Round t away from zero to 23 bits.
    let bits = (t.to_bits().wrapping_add(0x8000_0000)) & 0xFFFF_FFFF_C000_0000;
    t = f64::from_bits(bits);

    // one step Newton iteration to 53 bits with error < 0.667 ulps
    let s = t * t; // t*t is exact
    r = x / s; // error <= 0.5 ulps; |r| < |t|
    let w = t + t; // t+t is exact
    r = (r - t) / (w + r); // r-t is exact; w+r ~= 3*t
    madd(t, r, t) // error <= 0.5 + 0.5/3 + epsilon
}

/// `Math.sin`.
pub fn sin(x: f64) -> f64 {
    let mut y = [0.0f64; 2];
    let z = 0.0;
    let ix = hi(x) & 0x7FFF_FFFF;
    if ix <= 0x3FE921FB {
        // |x| ~< pi/4
        kernel_sin(x, z, 0)
    } else if ix >= 0x7FF0_0000 {
        // sin(Inf or NaN) is NaN
        nan_of(x)
    } else {
        // argument reduction needed
        let n = ieee754_rem_pio2(x, &mut y);
        match n & 3 {
            0 => kernel_sin(y[0], y[1], 1),
            1 => kernel_cos(y[0], y[1]),
            2 => -kernel_sin(y[0], y[1], 1),
            _ => -kernel_cos(y[0], y[1]),
        }
    }
}

/// `Math.tan`.
pub fn tan(x: f64) -> f64 {
    let mut y = [0.0f64; 2];
    let z = 0.0;
    let ix = hi(x) & 0x7FFF_FFFF;
    if ix <= 0x3FE921FB {
        // |x| ~< pi/4
        kernel_tan(x, z, 1)
    } else if ix >= 0x7FF0_0000 {
        // tan(Inf or NaN) is NaN
        nan_of(x) // NaN
    } else {
        // argument reduction needed
        let n = ieee754_rem_pio2(x, &mut y);
        // 1 -- n even, -1 -- n odd
        kernel_tan(y[0], y[1], 1 - ((n & 1) << 1))
    }
}

/// `Math.cosh`.
pub fn cosh(x: f64) -> f64 {
    const KCOSH_OVERFLOW: f64 = 710.4758600739439;
    const ONE: f64 = 1.0;
    const HALF: f64 = 0.5;
    const HUGE: f64 = 1.0e+300;

    let ix = hi(x) & 0x7FFF_FFFF;

    // |x| in [0,0.5*log2], return 1+expm1(|x|)^2/(2*exp(|x|))
    if ix < 0x3FD62E43 {
        let t = expm1(fabs(x));
        let w = ONE + t;
        // For |x| < 2^-55, cosh(x) = 1
        if ix < 0x3C80_0000 {
            return w;
        }
        return ONE + (t * t) / (w + w);
    }

    // |x| in [0.5*log2, 22], return (exp(|x|)+1/exp(|x|)/2
    if ix < 0x4036_0000 {
        let t = exp(fabs(x));
        return madd(HALF, t, HALF / t);
    }

    // |x| in [22, log(maxdouble)], return half*exp(|x|)
    if ix < 0x4086_2E42 {
        return HALF * exp(fabs(x));
    }
    // |x| in [log(maxdouble), overflowthresold]
    if fabs(x) <= KCOSH_OVERFLOW {
        let w = exp(HALF * fabs(x));
        let t = HALF * w;
        return t * w;
    }

    // x is INF or NaN
    if ix >= 0x7FF0_0000 {
        return x * x;
    }

    // |x| > overflowthresold.
    HUGE * HUGE
}

/// `Math.sinh`.
pub fn sinh(x: f64) -> f64 {
    const KSINH_OVERFLOW: f64 = 710.4758600739439;
    const TWO_M28: f64 = 3.725290298461914e-09; // 2^-28, empty lower half
    const LOG_MAXD: f64 = 709.7822265625; // 0x40862E42 00000000, empty lower half
    const SHUGE: f64 = 1.0e307;

    let h = if x < 0.0 { -0.5 } else { 0.5 };
    // |x| in [0, 22]. return sign(x)*0.5*(E+E/(E+1))
    let ax = fabs(x);
    if ax < 22.0 {
        // For |x| < 2^-28, sinh(x) = x
        if ax < TWO_M28 {
            return x;
        }
        let t = expm1(ax);
        if ax < 1.0 {
            return h * madd(2.0, t, -(t * t / (t + 1.0)));
        }
        return h * (t + t / (t + 1.0));
    }
    // |x| in [22, log(maxdouble)], return 0.5 * exp(|x|)
    if ax < LOG_MAXD {
        return h * exp(ax);
    }
    // |x| in [log(maxdouble), overflowthreshold]
    // overflowthreshold = 710.4758600739426
    if ax <= KSINH_OVERFLOW {
        let w = exp(0.5 * ax);
        let t = h * w;
        return t * w;
    }
    // |x| > overflowthreshold or x = NaN, return inf
    // NaN result for NaN input
    x * SHUGE
}

/// `Math.tanh`.
pub fn tanh(x: f64) -> f64 {
    const TINY: f64 = 1.0e-300;
    const ONE: f64 = 1.0;
    const TWO: f64 = 2.0;
    const HUGE: f64 = 1.0e300;

    let jx = hi(x);
    let ix = jx & 0x7FFF_FFFF;

    // x is INF or NaN
    if ix >= 0x7FF0_0000 {
        if jx >= 0 {
            return ONE / x + ONE; // tanh(+-inf)=+-1
        } else {
            return ONE / x - ONE; // tanh(NaN) = NaN
        }
    }

    let z;
    // |x| < 22
    if ix < 0x4036_0000 {
        // |x|<22
        if ix < 0x3E30_0000 {
            // |x|<2**-28
            if HUGE + x > ONE {
                return x; // tanh(tiny) = tiny with inexact
            }
        }
        if ix >= 0x3FF0_0000 {
            // |x|>=1
            let t = expm1(TWO * fabs(x));
            z = ONE - TWO / (t + TWO);
        } else {
            let t = expm1(-TWO * fabs(x));
            z = -t / (t + TWO);
        }
    } else {
        // |x| >= 22, return +-1
        z = ONE - TINY; // raise inexact flag
    }
    if jx >= 0 { z } else { -z }
}
