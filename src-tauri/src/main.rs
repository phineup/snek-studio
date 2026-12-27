// Copyright (c) 2026 Phineup. All rights reserved. Proprietary; see LICENSE.

// Prevents an extra console window on Windows in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    snek_studio_lib::run()
}
