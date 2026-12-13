//! Takes the GUI into the executable. Without `npm run build` in `web/` before, the
//! executable only says that it has none, so that working on the server needs no Node.js.

use std::{env, error::Error, fs, path::Path};

const FILES: [&str; 4] = ["index.html", "app.js", "app.css", "icon.svg"];
const MISSING: &str = "<!doctype html>\n<title>3lisx</title>\n\
    <p>This 3lisx was built without the GUI. The API is available.</p>\n";

fn main() -> Result<(), Box<dyn Error>> {
    println!("cargo::rerun-if-changed=../../web/dist");
    let built = Path::new("../../web/dist");
    let target = env::var("OUT_DIR")?;
    let exists = built.join("index.html").exists();
    for name in FILES {
        let target = Path::new(&target).join(name);
        match (exists, name) {
            (true, _) => fs::write(target, fs::read(built.join(name))?)?,
            (false, "index.html") => fs::write(target, MISSING)?,
            (false, _) => fs::write(target, "")?,
        }
    }
    Ok(())
}
