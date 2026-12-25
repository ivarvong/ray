//! Joins the tracer to `scope`, so that neither has to know the other.

use std::sync::Mutex;
use trace::Work;

/// Makes each pass a stage and each tile or batch a piece of it.
pub struct Follow<F> {
    pass: Mutex<Option<scope::Span>>,
    progress: F,
}

impl<F: Fn(f64) + Sync> Follow<F> {
    pub fn new(progress: F) -> Self {
        Follow { pass: Mutex::new(None), progress }
    }
}

impl<F: Fn(f64) + Sync> trace::Watch for Follow<F> {
    fn pass(&self, name: &'static str, pieces: usize) {
        let mut stage = scope::stage(name);
        stage.note("render.pieces.planned", pieces);
        *self.pass.lock().unwrap_or_else(|e| e.into_inner()) = Some(stage);
    }
    fn pass_done(&self) {
        self.pass.lock().unwrap_or_else(|e| e.into_inner()).take();
    }
    fn begin(&self, piece: usize) {
        scope::begin(piece);
    }
    fn end(&self, w: Work) {
        scope::end(scope::Work { rays: w.rays, paths: w.paths, nodes: w.nodes, leaves: w.leaves });
    }
    fn progress(&self, done: f64) {
        (self.progress)(done);
    }
}

/// Noise left in a typical pixel (the median one), as a share of its brightness.
pub fn noise(f: &spectra::Frame) -> f64 {
    let middle = |mut v: Vec<f64>| {
        if v.is_empty() {
            0.0
        } else {
            let n = v.len() / 2;
            *v.select_nth_unstable_by(n, f64::total_cmp).1
        }
    };
    let light: Vec<f64> = f.xyz.iter().map(|p| p[1] as f64).collect();
    let dark = 0.25 * middle(light.clone()) + 1e-300;
    middle(light.iter().zip(&f.variance_y).map(|(y, v)| (*v as f64).sqrt() / (y + dark)).collect())
}
