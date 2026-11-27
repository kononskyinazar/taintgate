use ts_rs::TS;

// Smoke type for the ts-rs export path; P1-01 replaces it.
#[derive(TS)]
#[ts(export)]
pub struct Ping {
    pub id: u32,
    pub label: String,
}
