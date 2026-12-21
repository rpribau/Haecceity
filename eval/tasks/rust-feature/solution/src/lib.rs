pub mod stats;

#[derive(Debug, Clone, PartialEq)]
pub struct Summary {
    pub count: usize,
    pub mean: Option<f64>,
    pub median: Option<f64>,
}

pub fn summarize(xs: &[f64]) -> Summary {
    Summary {
        count: xs.len(),
        mean: stats::mean(xs),
        median: stats::median(xs),
    }
}
