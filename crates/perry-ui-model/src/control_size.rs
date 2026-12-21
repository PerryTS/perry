//! The sizes of `widgetSetControlSize`.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlSize {
    Mini,
    Small,
    Regular,
    Large,
}

impl From<i64> for ControlSize {
    /// The number that a program writes. One without a size is the regular one.
    fn from(size: i64) -> Self {
        match size {
            0 => Self::Mini,
            1 => Self::Small,
            3 => Self::Large,
            _ => Self::Regular,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::ControlSize::{self, *};

    #[test]
    fn the_numbers_are_the_documented_ones() {
        let sizes = [0, 1, 2, 3, 4, -1].map(ControlSize::from);
        assert_eq!(sizes, [Mini, Small, Regular, Large, Regular, Regular]);
    }
}
