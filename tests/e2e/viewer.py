from pathlib import Path
import subprocess
import sys
import tempfile
from urllib.parse import quote

from selenium import webdriver
from selenium.webdriver.common.by import By
from selenium.webdriver.common.keys import Keys
from selenium.webdriver.firefox.options import Options
from selenium.webdriver.support.ui import WebDriverWait


def wait_for(driver, condition):
    return WebDriverWait(driver, 12).until(condition)


def main():
    cli = Path(sys.argv[1]).resolve()
    project = Path(sys.argv[2]).resolve()
    port_id = "port-" + "alerts::count_high::parameter:0".encode().hex()

    with tempfile.TemporaryDirectory(prefix="agentlang-viewer-e2e-") as temporary:
        html = Path(temporary) / "split-alerts.html"
        subprocess.run(
            [str(cli), "view", "--export", str(project), str(html)],
            check=True,
        )

        options = Options()
        options.add_argument("-headless")
        driver = webdriver.Firefox(options=options)
        try:
            driver.set_window_size(1280, 900)
            driver.get(f"{html.as_uri()}#{quote(port_id)}")
            wait_for(
                driver,
                lambda browser: browser.execute_script(
                    "return document.body.dataset.projection"
                )
                == "data",
            )
            wait_for(
                driver,
                lambda browser: "parameter"
                in browser.find_element(By.ID, "graph-inspector").text,
            )
            assert (
                driver.find_element(
                    By.CSS_SELECTOR, "button[data-set-projection='data']"
                ).get_attribute("aria-pressed")
                == "true"
            )
            port_button = driver.find_element(
                By.CSS_SELECTOR,
                "button[data-select-port='alerts::count_high::parameter:0']",
            )
            assert port_button.get_attribute("aria-pressed") == "true"
            technical = driver.find_element(By.ID, "inspector-technical")
            assert (
                driver.find_element(
                    By.CSS_SELECTOR, "button[data-set-mode='prose']"
                ).get_attribute("aria-pressed")
                == "true"
            )
            assert not technical.is_displayed()
            driver.find_element(
                By.CSS_SELECTOR, "button[data-set-mode='details']"
            ).click()
            wait_for(driver, lambda _browser: technical.is_displayed())
            assert "U64" in technical.text
            driver.find_element(
                By.CSS_SELECTOR, "button[data-set-projection='flow']"
            ).click()
            wait_for(
                driver,
                lambda browser: browser.execute_script(
                    "return document.body.dataset.projection"
                )
                == "flow",
            )
            assert "U64" in technical.text
            assert port_button.get_attribute("aria-pressed") == "true"
            assert (
                driver.find_element(
                    By.CSS_SELECTOR, "button[data-set-mode='details']"
                ).get_attribute("aria-pressed")
                == "true"
            )
            driver.find_element(
                By.CSS_SELECTOR, "button[data-set-mode='prose']"
            ).click()
            assert not technical.is_displayed()
            driver.find_element(
                By.CSS_SELECTOR, "button[data-set-projection='data']"
            ).click()

            driver.get(html.as_uri())
            driver.find_element(
                By.CSS_SELECTOR, "button[data-set-mode='details']"
            ).click()
            driver.find_element(
                By.CSS_SELECTOR, "button[data-set-projection='data']"
            ).click()
            initially_open = driver.execute_script(
                "return [...document.querySelectorAll('details[open]')].map(scope => scope.dataset.scopeAnchor)"
            )
            search = driver.find_element(By.ID, "graph-search")
            search.send_keys("parameter:0")
            port = wait_for(
                driver,
                lambda browser: browser.find_element(
                    By.CSS_SELECTOR,
                    "li[data-port='alerts::count_high::parameter:0']",
                ),
            )
            wait_for(driver, lambda _browser: port.is_displayed())
            search.send_keys(Keys.CONTROL, "a", Keys.BACKSPACE)
            restored_open = driver.execute_script(
                "return [...document.querySelectorAll('details[open]')].map(scope => scope.dataset.scopeAnchor)"
            )
            assert restored_open == initially_open, (
                f"search changed disclosure state: before={initially_open}, after={restored_open}"
            )
            driver.find_element(
                By.CSS_SELECTOR, "button[data-set-projection='flow']"
            ).click()
            driver.execute_script(
                "document.querySelectorAll('details').forEach(scope => scope.open = true)"
            )
            driver.find_element(
                By.CSS_SELECTOR, "button[data-set-mode='details']"
            ).click()
            link = wait_for(
                driver,
                lambda browser: browser.find_element(
                    By.CSS_SELECTOR, "a[data-call-link='alerts::count_high']"
                ),
            )
            target_anchor = link.get_attribute("href").split("#", 1)[1]
            node_button = driver.execute_script(
                "return arguments[0].closest('[data-node]').querySelector(':scope > button[data-select-node]')",
                link,
            )
            driver.execute_script(
                "arguments[0].scrollIntoView({block:'center'}); arguments[0].focus({preventScroll:true});",
                node_button,
            )
            caller_scroll_y = driver.execute_script("return window.scrollY")
            node_button.send_keys(Keys.ENTER)
            wait_for(
                driver,
                lambda browser: browser.execute_script(
                    "return location.hash.slice(1)"
                )
                == target_anchor,
            )
            route = driver.execute_script(
                "return {anchor:history.state.anchor,index:history.state.routeIndex,anchors:history.state.routeAnchors,callerScroll:history.state.routeViews[0].scrollY}"
            )
            assert route["anchor"] == target_anchor
            assert route["index"] == 1
            assert len(route["anchors"]) == 2
            assert route["callerScroll"] > 0
            caller_anchor = route["anchors"][0]

            driver.refresh()
            wait_for(
                driver,
                lambda browser: browser.execute_script(
                    "return location.hash.slice(1)"
                )
                == target_anchor,
            )
            restored = driver.execute_script(
                "return {index:history.state.routeIndex,anchors:history.state.routeAnchors}"
            )
            assert restored["index"] == 1
            assert len(restored["anchors"]) == 2
            assert (
                driver.find_element(By.CSS_SELECTOR, "button[data-set-mode='details']")
                .get_attribute("aria-pressed")
                == "false"
            )

            driver.find_element(By.ID, "graph-back").click()
            wait_for(
                driver,
                lambda browser: browser.execute_script(
                    "return location.hash.slice(1)"
                )
                == caller_anchor,
            )
            wait_for(
                driver,
                lambda browser: abs(
                    browser.execute_script("return window.scrollY") - route["callerScroll"]
                )
                <= 1,
            )
            assert driver.find_element(By.ID, "graph-forward").get_attribute("disabled") is None
            driver.find_element(By.ID, "graph-forward").click()
            wait_for(
                driver,
                lambda browser: browser.execute_script(
                    "return location.hash.slice(1)"
                )
                == target_anchor,
            )
            driver.execute_script(
                "document.getElementById(arguments[0]).remove()", target_anchor
            )
            driver.find_element(By.ID, "graph-back").click()
            wait_for(
                driver,
                lambda browser: browser.execute_script(
                    "return location.hash.slice(1)"
                )
                == caller_anchor,
            )
            driver.find_element(By.ID, "graph-forward").click()
            wait_for(
                driver,
                lambda browser: browser.execute_script(
                    "return document.getElementById('inspector-title').textContent"
                )
                == "Stale graph location",
            )
            driver.set_window_size(390, 844)
            wait_for(
                driver,
                lambda browser: browser.execute_script(
                    "return document.documentElement.scrollWidth <= window.innerWidth + 1"
                ),
            )
            print(
                "viewer e2e: mode visibility and selection across projection switch; "
                "typed-port search/disclosure restoration, direct hash, keyboard drill-down, "
                "viewport restoration, stale-route handling, narrow-layout overflow, reload, and Back/Forward passed"
            )
        finally:
            driver.quit()


if __name__ == "__main__":
    main()
