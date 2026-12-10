//! Where the simulator's news from a running script arrives (`CoreEvent::ScriptNotify` with kind `sim`).
//! A child module of `app`, so that the simulator panel can reach the app's own state from here.

use serde_json::Value;

use super::*;

impl App {
    /// A simulator run (an ordinary script run) reports the hit counts of its rules: `data` is the payload of
    /// `tw.notify("sim", data)`.
    pub fn on_sim_notify(&mut self, run: u64, data: Value) {
        self.sim.on_notify(run, &data);
    }
}
