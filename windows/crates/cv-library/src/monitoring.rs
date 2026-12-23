//! `monitoring.py`: polls for clips and runs them after the game.

use std::sync::Arc;

use cv_core::{Json, Result};

use crate::discovery::DiscoveryService;
use crate::{Clock, Emit, Storage};

pub struct Coordinator;

impl Coordinator {
    /// Python's defaults are 5 poll seconds and 60 cooldown seconds.
    pub fn new(
        storage: Arc<Storage>,
        discovery: Arc<DiscoveryService>,
        process_queue: Box<dyn Fn() -> Result<Json> + Send + Sync>,
        emit: Emit,
        poll_seconds: f64,
        cooldown_seconds: f64,
        clock: Clock,
    ) -> Self {
        todo!()
    }

    pub fn set_game_active(&self, active: bool) {
        todo!()
    }

    /// One round of polling. Python lets errors out of here, and the thread reports them.
    pub fn tick(&self) -> Result<()> {
        todo!()
    }

    /// Starts the thread unless it runs.
    pub fn start(self: &Arc<Self>) {
        todo!()
    }

    pub fn stop(&self) {
        todo!()
    }
}
