//! Cache of line routes for one system and model revision (#216).
//!
//! Routing every line is the most expensive part of painting the canvas. The routes
//! only depend on the system, which only changes when the model revision changes, so
//! they are kept between frames.
use super::route::{all_paths, LinePath};
use sim_core::model::System;
use sim_core::path::SystemPath;

/// Routes of the lines of one system, valid for one model revision.
#[derive(Debug, Default)]
pub struct RouteCache {
    key: Option<(u64, SystemPath)>,
    routes: Vec<LinePath>,
    computations: u64,
}

impl RouteCache {
    /// New empty cache.
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the cached routes, computing them when `revision` or `path` changed.
    pub fn routes(&mut self, revision: u64, path: &SystemPath, sys: &System) -> &[LinePath] {
        let fresh = matches!(&self.key, Some((r, p)) if *r == revision && p == path);
        if !fresh {
            self.routes = all_paths(sys);
            self.key = Some((revision, path.clone()));
            self.computations += 1;
        }
        &self.routes
    }

    /// Number of times routes were computed (for tests).
    pub fn computations(&self) -> u64 {
        self.computations
    }
}
