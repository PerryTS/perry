/// The width and height of an ad banner, 320×50 for an unknown size.
pub fn size(key: &str) -> (f64, f64) {
    match key {
        "large-banner" => (320.0, 100.0),
        "medium-rectangle" => (300.0, 250.0),
        "full-banner" => (468.0, 60.0),
        "leaderboard" => (728.0, 90.0),
        _ => (320.0, 50.0),
    }
}
