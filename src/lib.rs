#![doc = include_str!("../README.md")]
//! Typed scheduling kernels, validators and a shared cooperative work budget.
mod budget;
pub use budget::{Budget, Cancellation};
pub mod parallel {
    pub mod batch;
    pub mod compact_tardiness;
    pub mod late_jobs;
    pub mod load_balance;
    pub mod weighted_completion;
    pub mod weighted_tardiness;
}
pub mod project {
    pub mod calendar_project;
    pub mod lag_packing;
    pub mod line_balance;
    pub mod lot_sizing;
    pub mod multimode_rcpsp;
    pub mod order_windows;
    pub mod peak_cost;
    pub mod u_line;
}
pub mod shop {
    pub mod flexible;
    pub mod flow_shop;
    pub mod job_shop;
    pub mod no_wait;
}
pub mod energy {
    pub mod common_commitment;
    pub mod tree_profit;
    pub mod unit_commitment;
}
pub mod roster {
    pub mod crew_recovery;
    pub mod crew_roster;
    pub mod duty_partition;
    pub mod nurse_scheduling;
    pub mod personal_roster;
    pub mod shift_roster;
}
pub mod transit {
    pub mod bus_timetable;
    pub mod depot_routes;
    pub mod rail_timetable;
    pub mod vehicle_crew;
}
pub mod scenario {
    pub mod robust_appointments;
    pub mod scenario_assignment;
    pub mod surgery;
    pub mod surgery_recourse;
}
pub mod terminal {
    pub mod air_traffic;
    pub mod baggage;
    pub mod crane_profile;
    pub mod cyclic_berth;
    pub mod gantry;
    pub mod lock_quay;
    pub mod quay_calls;
}
mod interface;
pub use interface::{run_json, MODELS};

#[doc(hidden)]
pub use interface::{run_pair_json, PairLimits};
