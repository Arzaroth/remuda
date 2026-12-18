import sys
from pathlib import Path
from evidence import node_install, run

NODE = True
PATHS = ("web/",)
SCENE = "Overview with synthetic provider state"
WORKLOAD = (
    "Dashboard startup through first overview render including Chromium and Playwright"
)


def install():
    run(sys.executable, "-m", "pip", "install", "playwright==1.60.0")
    run(
        sys.executable,
        "-m",
        "playwright",
        "install",
        "--with-deps",
        "chromium",
        "--only-shell",
    )


def prepare(root):
    web = root / "web"
    node_install(web)
    run("node", "node_modules/vite/bin/vite.js", "build", cwd=web)
    return [sys.executable, Path(__file__).with_name("scenes") / "overview.py"]


def capture(root):
    run(
        sys.executable,
        Path(__file__).with_name("scenes") / "overview.py",
        "--capture",
        cwd=root,
    )
    return root / "overview.png"


RUST = (
    ("src/", "crates/", "Cargo.", "rust-toolchain.toml"),
    "remuda",
    "a_request_without_a_key_is_refused_in_the_clients_shape",
    "Local proxy startup and two unauthorized requests including test process startup",
)
