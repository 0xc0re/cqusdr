//! One planner for the whole process, so equal sizes share their tables.

use cq_proto::Iq;
use rustfft::{Fft, FftPlanner};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

static PLANNER: LazyLock<Mutex<FftPlanner<f32>>> = LazyLock::new(|| Mutex::new(FftPlanner::new()));

/// A transform with its own work space, so running it never allocates.
#[derive(Clone)]
pub struct Transform {
    plan: Arc<dyn Fft<f32>>,
    scratch: Vec<Iq>,
}

impl Transform {
    pub fn forward(len: usize) -> Self {
        Self::from_plan(PLANNER.lock().unwrap_or_else(PoisonError::into_inner).plan_fft_forward(len))
    }

    pub fn inverse(len: usize) -> Self {
        Self::from_plan(PLANNER.lock().unwrap_or_else(PoisonError::into_inner).plan_fft_inverse(len))
    }

    fn from_plan(plan: Arc<dyn Fft<f32>>) -> Self {
        let scratch = vec![Iq::default(); plan.get_inplace_scratch_len()];
        Self { plan, scratch }
    }

    pub fn run(&mut self, data: &mut [Iq]) {
        self.plan.process_with_scratch(data, &mut self.scratch);
    }
}
