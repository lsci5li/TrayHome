"""Prepare a release in the runner checkout without committing back to main."""
import os
import re
import subprocess
from pathlib import Path


def git(*args):
    return subprocess.check_output(["git", *args], encoding="utf-8").strip()


def prepare():
    versions = [tuple(map(int, tag[1:].split("."))) for tag in git("tag").splitlines()
                if re.fullmatch(r"v[0-9]+\.[0-9]+\.[0-9]+", tag)]
    major, minor, patch = max(versions)
    previous = f"v{major}.{minor}.{patch}"
    if git("rev-parse", "HEAD") == git("rev-parse", previous + "^{commit}"):
        print(f"Already tagged {previous}")
        return
    # Never publish an older commit as Latest when rerunning a past workflow.
    git("merge-base", "--is-ancestor", previous, "HEAD")
    version = f"{major}.{minor}.{patch + 1}"
    for filename, prefix in [
        ("Cargo.toml", r'^version = "'),
        ("Cargo.lock", r'^name = "trayhome"\nversion = "'),
        ("assets/trayhome.manifest", r'name="TrayHome" version="'),
    ]:
        path = Path(filename)
        updated, count = re.subn(f"({prefix})" + r"\d+\.\d+\.\d+",
                                 lambda match: match[1] + version,
                                 path.read_text(encoding="utf-8"), flags=re.MULTILINE)
        if count != 1:
            raise ValueError(f"Expected one TrayHome version in {filename}")
        path.write_text(updated, encoding="utf-8")

    tag = f"v{version}"
    changes = git("log", "--no-merges", "--format=- %s (%h)", f"{previous}..HEAD")
    repo = os.environ["GITHUB_REPOSITORY"]
    notes = (f"下载并解压 `TrayHome-win-x64.zip`，将程序和 DLL 保留在同一目录。\n\n"
             f"## 更新内容\n\n{changes}\n\n"
             f"[完整变更](https://github.com/{repo}/compare/{previous}...{tag})\n")
    Path("release-notes.md").write_text(notes, encoding="utf-8")
    with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as output:
        print(f"tag={tag}", file=output)
    print(f"Preparing {tag}")


if __name__ == "__main__":
    prepare()
