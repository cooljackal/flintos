#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Create a standalone application pinned to the current FlintOS commit."""

import argparse
import json
from pathlib import Path
import shutil
import subprocess

ROOT = Path(__file__).resolve().parents[1]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path, help="new application directory")
    parser.add_argument("--local", action="store_true",
                        help="use this Git checkout instead of GitHub for unpublished commits")
    args = parser.parse_args()
    app = args.directory.resolve()
    if app.is_relative_to(ROOT):
        parser.error("choose a directory outside the FlintOS checkout")
    if app.exists():
        parser.error("choose a new directory")
    rev = subprocess.check_output(
        ["git", "rev-parse", "--verify", "HEAD"], cwd=ROOT, text=True
    ).strip()
    url = ROOT.as_uri() if args.local else "https://github.com/cooljackal/flintos.git"
    source = f'git = {json.dumps(url)}, rev = "{rev}"'
    app.mkdir(parents=True)
    (app / "src").mkdir()
    (app / ".cargo").mkdir()
    for name in ("src/main.rs", "build.rs"):
        shutil.copyfile(ROOT / "apps/examples/hello" / name, app / name)
    # Cargo reads target flags from the application, not its dependencies.
    shutil.copyfile(ROOT / ".cargo/config.toml", app / ".cargo/config.toml")
    (app / ".gitignore").write_text("/target/\n", encoding="utf-8")
    (app / "Cargo.toml").write_text(f"""# SPDX-License-Identifier: Apache-2.0
[package]
name = "flint-app"
version = "0.1.0"
edition = "2021"
publish = false

[workspace]

[dependencies]
kernel = {{ {source}, default-features = false }}
api = {{ {source} }}

[build-dependencies]
build = {{ {source} }}

[profile.dev]
opt-level = 1
panic = "abort"

[profile.release]
opt-level = "z"
lto = true
codegen-units = 1
panic = "abort"
""", encoding="utf-8")
    print(f"Created {app} using {url} at {rev}")


if __name__ == "__main__":
    main()
