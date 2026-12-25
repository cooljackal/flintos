# SPDX-License-Identifier: Apache-2.0
"""Check that each Breaking entry links to its own upgrade instructions."""

import re
from pathlib import Path

guide = Path("site/src/content/docs/users/upgrading.md").read_text(encoding="utf-8")
headings = re.findall(r"^### (.+)$", guide, re.MULTILINE)
anchors = [title.lower().replace(" ", "-") for title in headings]
used = set()
breaking = False
for number, line in enumerate(Path("CHANGELOG.md").read_text(encoding="utf-8").splitlines(), 1):
    if line.startswith(("## ", "### ")):
        breaking = line == "### Breaking"
    if breaking and line.startswith("- "):
        link = re.search(r"\(https://flintos\.dev/users/upgrading/#([a-z0-9-]+)\)", line)
        if not link or anchors.count(link[1]) != 1 or link[1] in used:
            raise SystemExit(f"CHANGELOG.md:{number}: link to a unique migration heading")
        used.add(link[1])

print(f"Checked {len(used)} migration links")
