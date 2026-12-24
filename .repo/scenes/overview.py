import sys
from pathlib import Path
from urllib.parse import urlsplit
from playwright.sync_api import sync_playwright

state = {
    "store": "/example",
    "providers": [{"id": "codex", "name": "Codex"}, {"id": "claude", "name": "Claude"}],
    "credentials": [],
    "live": [],
    "shown": {},
    "usage": None,
    "health": {"vitals": [], "tokengauge": False, "switchedAt": {}},
    "proxy": {"enabled": False, "port": 8317, "keys": [], "routes": [], "baseUrls": {}},
}


usage = {
    "/api/usage/spend": {"export": {"generatedAt": 0, "rows": []}, "logins": {}},
    "/api/usage/requests": {"since": 0, "rows": []},
}


def respond(route):
    url = route.request.url
    path = urlsplit(url).path
    if url == "https://example.invalid/":
        route.fulfill(path=Path("web/dist/serve.html"), content_type="text/html")
    elif url == "https://example.invalid/api/state":
        route.fulfill(json=state)
    elif url == "https://example.invalid/api/events":
        route.fulfill(content_type="text/event-stream", body="")
    elif url.startswith("https://example.invalid/api/") and path in usage:
        route.fulfill(json=usage[path])
    elif url.startswith("https://example.invalid/api/"):
        route.fulfill(json={})
    else:
        route.abort()


with sync_playwright() as driver:
    browser = driver.chromium.launch(headless=True)
    page = browser.new_page(
        viewport={"width": 1180, "height": 780}, service_workers="block"
    )
    errors = []
    page.on("pageerror", lambda error: errors.append(str(error)))
    page.route("**/*", respond)
    page.goto("https://example.invalid/#fixture")
    page.get_by_role("heading", name="Overview", exact=True).wait_for(timeout=5000)
    page.evaluate("document.fonts.ready")
    if errors:
        raise RuntimeError(errors)
    if "--capture" in sys.argv:
        page.screenshot(path="overview.png", animations="disabled")
    browser.close()
