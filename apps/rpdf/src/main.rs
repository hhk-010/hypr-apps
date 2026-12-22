//! rPDF: a small PDF viewer driven by Vim keys.

mod app;
mod document;
mod footer;
mod found;
mod keys;
mod layout;
mod outline;

use std::env;
use std::path::PathBuf;

fn main() {
    let file = env::args_os().nth(1).map(PathBuf::from);
    viewer::run("rPDF", [900.0, 1000.0], move |cc| Box::new(app::Viewer::new(cc, file)));
}
