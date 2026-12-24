//! Runtime settings compatibility boundary is retired.
//!
//! Canonical review is always enabled and is owned by Core's deterministic
//! Quality Gate and role-verdict validation. There is no operator toggle,
//! persisted flag, or override surface in this module; `factory_settings`
//! retains only its row identity and `updated_at` audit timestamp.
