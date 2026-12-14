// SPDX-License-Identifier: GPL-3.0-only

// En Windows, sin ventana de consola en las compilaciones de publicación.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    cuelebre_desktop::run();
}
