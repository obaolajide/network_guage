/// Decimal display units. Measurements and CSV exports retain exact byte counts.
pub fn bytes(value: u128) -> String {
    if value < 1_000 {
        return format!("{value} B");
    }
    let mut unit = if value < 1_000_000 {
        0
    } else if value < 1_000_000_000 {
        1
    } else {
        2
    };
    let divisors = [1_000, 1_000_000, 1_000_000_000];
    let labels = ["KB", "MB", "GB"];
    loop {
        let divisor = divisors[unit];
        // Round the remainder separately to avoid overflow or floating-point loss.
        let fraction = ((value % divisor) * 100 + divisor / 2) / divisor;
        let whole = value / divisor + fraction / 100;
        if whole == 1_000 && unit < 2 {
            unit += 1;
            continue;
        }
        return format!("{whole}.{:02} {}", fraction % 100, labels[unit]);
    }
}
