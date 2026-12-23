//! Constant-time comparison for bearer tokens and digest strings.
//!
//! The sole implementation is the maintained [`mod@constant_time_eq`] crate. Callers
//! compare locally supplied bearer values with an expected value; this module
//! makes no authorization decision and grants no authority.
//!
//! Equal-length inputs are compared without data-dependent branches. Unequal
//! lengths return `false` without comparing contents; every current call site
//! compares fixed-length digests/capabilities or a bounded caller token whose
//! length is not secret.

/// Compare two byte strings without leaking the position of the first mismatch.
///
/// Returns `false` when the lengths differ. Length is not secret at these call
/// sites: digests are fixed at 64 hex characters, and caller tokens are already
/// length-bounded before this comparison.
#[must_use]
pub fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    constant_time_eq::constant_time_eq(left, right)
}

#[cfg(test)]
mod tests {
    use super::constant_time_eq;

    #[test]
    fn accepts_only_exact_equal_inputs() {
        assert!(constant_time_eq(b"", b""));
        assert!(constant_time_eq(b"secret", b"secret"));
        assert!(constant_time_eq(&[0u8; 32], &[0u8; 32]));
        assert!(!constant_time_eq(b"secret", b"secreT"));
        assert!(!constant_time_eq(b"secret", b"secret "));
        assert!(!constant_time_eq(b"secret", b"secre"));
        assert!(!constant_time_eq(b"", b"x"));
        assert!(!constant_time_eq(b"x", b""));
    }

    #[test]
    fn every_single_byte_change_is_rejected() {
        let expected = b"factory-constant-time-comparison";
        for index in 0..expected.len() {
            let mut changed = expected.to_vec();
            changed[index] ^= 0x01;
            assert!(!constant_time_eq(expected, &changed));
        }
    }
}
