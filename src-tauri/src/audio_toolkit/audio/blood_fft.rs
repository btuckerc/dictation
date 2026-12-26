use rustfft::num_complex::Complex32;

extern "C" {
    fn blood_thread_enter() -> i32;
    fn blood_thread_leave();
    fn dictation_fft_forward(x: *mut f32, len: usize, roots: *const f32, roots_len: usize) -> u64;
}

pub(super) struct Spectrum {
    roots: Vec<f32>,
    scratch: Vec<[f32; 2]>,
}

impl Spectrum {
    pub(super) fn new(n: usize) -> Option<Self> {
        if !matches!(n, 256 | 512 | 1024 | 2048) {
            return None;
        }
        let roots = (0..n / 2)
            .flat_map(|i| {
                let angle = -std::f64::consts::TAU * i as f64 / n as f64;
                [angle.cos() as f32, angle.sin() as f32]
            })
            .collect();
        Some(Self {
            roots,
            scratch: vec![[0.0; 2]; n],
        })
    }

    // Commit the result only on success. A trap can leave a partial transform.
    pub(super) fn process(&mut self, input: &mut [Complex32]) -> bool {
        if input.len() != self.roots.len() {
            return false;
        }
        for (pair, value) in self.scratch.iter_mut().zip(input.iter()) {
            *pair = [value.re, value.im];
        }
        // SAFETY: enter and leave on the calling thread, even if the plan
        // moved since construction. The synchronous export borrows disjoint
        // buffers in f32 units, with exclusive access to scratch. No pointers
        // escape and no Rust code that can unwind runs while registered.
        let scratch = self.scratch.as_flattened_mut();
        let ok = unsafe {
            if blood_thread_enter() != 0 {
                return false;
            }
            let result = dictation_fft_forward(
                scratch.as_mut_ptr(),
                scratch.len(),
                self.roots.as_ptr(),
                self.roots.len(),
            );
            blood_thread_leave();
            result == 1
        };
        if ok {
            for (value, pair) in input.iter_mut().zip(&self.scratch) {
                *value = Complex32::new(pair[0], pair[1]);
            }
        }
        ok
    }
}
