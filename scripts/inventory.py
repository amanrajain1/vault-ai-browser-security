"""Generate a CycloneDX inventory from both lockfiles. Requires Python 3.11+."""
import base64
import json
import tomllib
from pathlib import Path

components = {}
def add(ecosystem, name, version, algorithm, digest):
    purl = f"pkg:{ecosystem}/{name.replace('@', '%40')}@{version}"
    components[purl] = dict(type="library", name=name, version=version, purl=purl,
                            hashes=[dict(alg=algorithm, content=digest)])

for item in tomllib.loads(Path("src-tauri/Cargo.lock").read_text(encoding="utf8"))["package"]:
    if "checksum" in item:
        add("cargo", item["name"], item["version"], "SHA-256", item["checksum"])
for path, item in json.loads(Path("package-lock.json").read_bytes())["packages"].items():
    if path:
        algorithm, value = item["integrity"].split("-", 1)
        add("npm", path.split("node_modules/")[-1], item["version"],
            algorithm.upper().replace("SHA", "SHA-"), base64.b64decode(value).hex())
report = dict(bomFormat="CycloneDX", specVersion="1.5", version=1,
              components=[components[k] for k in sorted(components)])
Path("sbom.cdx.json").write_text(json.dumps(report, indent=2)+"\n", encoding="utf8", newline="\n")
print(len(components), "locked components")
