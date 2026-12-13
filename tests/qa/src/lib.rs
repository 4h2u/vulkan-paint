//! Integration-test package for Vulkan Paint.
//!
//! The package intentionally has no production code: its only purpose is to
//! host the cross-crate integration tests in `tests/`. Keeping them in a
//! separate package (instead of a crate's `tests/` directory) isolates QA
//! ownership from the `crates/*/src` scopes.
