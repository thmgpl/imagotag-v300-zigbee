//! Przeliczenie napiecia ogniw CR2450 na procenty i progi.

/// Ponizej tego napiecia nie zaczynamy odswiezania (przetwornica panelu
/// moglaby zresetowac procesor w polowie rysowania).
pub const MIN_REFRESH_MV: u16 = 2_350;

/// Pozostala pojemnosc w polowkach procenta (jednostka ZCL 0x0021).
///
/// Ogniwo litowe Li-MnO2 dlugo trzyma ok. 2,9-3,0 V, a potem szybko spada,
/// dlatego krzywa jest lamana, a nie liniowa. To przyblizenie.
pub fn half_percent(mv: u16) -> u8 {
    const CURVE: [(u16, u8); 6] = [
        (2_200, 0),
        (2_500, 20),
        (2_700, 60),
        (2_850, 120),
        (2_950, 180),
        (3_000, 200),
    ];
    if mv <= CURVE[0].0 {
        return 0;
    }
    let mut i = 1;
    while i < CURVE.len() {
        let (x1, y1) = CURVE[i];
        if mv <= x1 {
            let (x0, y0) = CURVE[i - 1];
            let part = u32::from(mv - x0) * u32::from(y1 - y0) / u32::from(x1 - x0);
            return y0 + part as u8;
        }
        i += 1;
    }
    200
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curve_is_monotonic_and_clamped() {
        let mut last = 0;
        for mv in 1_800..3_700 {
            let now = half_percent(mv);
            assert!(now >= last && now <= 200);
            last = now;
        }
        assert_eq!(half_percent(1_900), 0);
        assert_eq!(half_percent(2_850), 120);
        assert_eq!(half_percent(3_300), 200);
    }
}
