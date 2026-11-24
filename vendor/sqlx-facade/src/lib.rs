//! First-party SQLx facade for compile-time/offline query macros.
//!
//! The workspace deliberately depends on `sqlx-core` + `sqlx-sqlite` directly
//! instead of the `sqlx` meta-crate: the meta-crate would add unused
//! MySQL/PostgreSQL backends and their dependency surface. SQLx query macros,
//! however, always expand to `::sqlx::...` paths. This tiny facade re-exports
//! the pinned core/sqlite API under the `sqlx` name and forwards the macro
//! helpers the generated code expects.
//!
//! It grants no authority. Query metadata is build-time evidence for SQL shape
//! and nullability; Core still owns persistence, authorization and policy.
//!
//! SQLite describes parameters by arity (`Either::Right`), so the macro path
//! that needs the `sqlx::ty_match` diagnostic helpers is not reachable for the
//! only enabled driver.

pub use sqlx_core::arguments::{Arguments, IntoArguments};
pub use sqlx_core::encode::Encode;
pub use sqlx_core::row::Row;
pub use sqlx_core::types::Type;
pub use sqlx_core::*;
pub use sqlx_sqlite as sqlite;
pub use sqlx_sqlite::{Sqlite, SqliteConnection, SqlitePool, SqliteRow, SqliteTransaction};

#[doc(hidden)]
pub use sqlx_core::query::query_with_result as __query_with_result;
#[doc(hidden)]
pub use sqlx_core::query_scalar::query_scalar_with_result as __query_scalar_with_result;
#[doc(hidden)]
pub use sqlx_macros as __macros;

/// Statically checked query. See `sqlx::query!`.
#[macro_export]
macro_rules! query {
    ($query:expr) => ({
        $crate::__macros::expand_query!(source = $query)
    });
    ($query:expr, $($args:tt)*) => ({
        $crate::__macros::expand_query!(source = $query, args = [$($args)*])
    });
}

/// Statically checked query mapped to a named record. See `sqlx::query_as!`.
#[macro_export]
macro_rules! query_as {
    ($out_struct:path, $query:expr) => ({
        $crate::__macros::expand_query!(record = $out_struct, source = $query)
    });
    ($out_struct:path, $query:expr, $($args:tt)*) => ({
        $crate::__macros::expand_query!(record = $out_struct, source = $query, args = [$($args)*])
    });
}

/// Statically checked single-column query. See `sqlx::query_scalar!`.
#[macro_export]
macro_rules! query_scalar {
    ($query:expr) => ({
        $crate::__macros::expand_query!(scalar = _, source = $query)
    });
    ($query:expr, $($args:tt)*) => ({
        $crate::__macros::expand_query!(scalar = _, source = $query, args = [$($args)*])
    });
}

/// Statically checked query loaded from a file. See `sqlx::query_file!`.
#[macro_export]
macro_rules! query_file {
    ($path:literal) => ({
        $crate::__macros::expand_query!(source_file = $path)
    });
    ($path:literal, $($args:tt)*) => ({
        $crate::__macros::expand_query!(source_file = $path, args = [$($args)*])
    });
}

/// Statically checked file query mapped to a named record.
#[macro_export]
macro_rules! query_file_as {
    ($out_struct:path, $path:literal) => ({
        $crate::__macros::expand_query!(record = $out_struct, source_file = $path)
    });
    ($out_struct:path, $path:literal, $($args:tt)*) => ({
        $crate::__macros::expand_query!(record = $out_struct, source_file = $path, args = [$($args)*])
    });
}

/// Statically checked single-column file query.
#[macro_export]
macro_rules! query_file_scalar {
    ($path:literal) => ({
        $crate::__macros::expand_query!(scalar = _, source_file = $path)
    });
    ($path:literal, $($args:tt)*) => ({
        $crate::__macros::expand_query!(scalar = _, source_file = $path, args = [$($args)*])
    });
}
