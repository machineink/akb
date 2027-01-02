// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! # akb-mcp
//!
//! A Model Context Protocol server for OKF bundles. [`tools::Toolbox`] is a
//! transport-agnostic registry (JSON in, JSON out); [`server`] serves it over
//! stdio with the official `rmcp` SDK.
#![warn(missing_docs)]

pub mod daemon;
mod ext_tools;
mod memory_tools;
pub mod remote;
pub mod server;
pub mod tools;

pub use server::{OkfServer, serve_stdio};
pub use tools::{Config, ToolSpec, Toolbox};
