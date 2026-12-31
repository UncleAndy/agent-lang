from contextlib import contextmanager
from functools import partial
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
import json
import subprocess
import sys
import tempfile
from threading import Thread
from urllib.parse import quote

from selenium import webdriver
from selenium.webdriver.common.action_chains import ActionChains
from selenium.webdriver.common.by import By
from selenium.webdriver.common.keys import Keys
from selenium.webdriver.firefox.options import Options
from selenium.webdriver.support.ui import WebDriverWait


def wait_for(driver, condition):
    return WebDriverWait(driver, 12).until(condition)


def diagram_mode_button(driver, mode):
    button = driver.execute_script(
        """
        const selected = document.querySelector(
          'button[data-select-node][aria-pressed="true"],button[data-select-port][aria-pressed="true"]'
        );
        const selectedDiagram = selected?.closest('.graph-diagram');
        if (selectedDiagram?.dataset.diagramProjection === document.body.dataset.projection) {
          return selectedDiagram.querySelector(`button[data-set-mode="${arguments[0]}"]`);
        }
        const anchor = location.hash.slice(1);
        const target = anchor ? document.getElementById(anchor) : null;
        const directDiagram = target?.closest('.graph-diagram');
        if (directDiagram?.dataset.diagramProjection === document.body.dataset.projection) {
          return directDiagram.querySelector(`button[data-set-mode="${arguments[0]}"]`);
        }
        const overview = target?.closest('.project-overview');
        if (overview) return overview.querySelector(`button[data-set-mode="${arguments[0]}"]`);
        const fn = target?.closest('details.function') ??
          document.activeElement?.closest('details.function');
        const diagram = fn?.querySelector(
          `.graph-diagram[data-diagram-projection="${document.body.dataset.projection}"]`
        ) ?? document.querySelector('.project-overview');
        return diagram?.querySelector(`button[data-set-mode="${arguments[0]}"]`);
        """,
        mode,
    )
    if button is None:
        raise AssertionError(f"No {mode!r} mode button for the current diagram")
    return button


def set_diagram_mode(driver, mode):
    diagram_mode_button(driver, mode).click()


def press_enter(driver, element):
    driver.execute_script(
        "arguments[0].scrollIntoView({block:'center'}); arguments[0].focus({preventScroll:true});",
        element,
    )
    state = driver.execute_script(
        "return {enabled:!arguments[0].disabled,focused:document.activeElement===arguments[0]};",
        element,
    )
    assert state["enabled"] and state["focused"], state
    ActionChains(driver).send_keys(Keys.ENTER).perform()


ARROW_ENDPOINT_GAP = """
const [container,path,atStart]=arguments;
const endpoint=path.getPointAtLength(atStart?0:path.getTotalLength());
const point=path.ownerSVGElement.createSVGPoint();
point.x=endpoint.x; point.y=endpoint.y;
const tip=point.matrixTransform(path.getScreenCTM());
const source=container.querySelector(`[data-layout-address="${CSS.escape(path.dataset.from)}"]`).getBoundingClientRect();
const target=container.querySelector(`[data-layout-address="${CSS.escape(path.dataset.to)}"]`).getBoundingClientRect();
const sourceCenter=[source.left+source.width/2,source.top+source.height/2];
const targetCenter=[target.left+target.width/2,target.top+target.height/2];
const vertical=Math.abs(targetCenter[1]-sourceCenter[1])>=Math.abs(targetCenter[0]-sourceCenter[0]);
const forward=vertical?targetCenter[1]>sourceCenter[1]:targetCenter[0]>sourceCenter[0];
if(vertical)return atStart?(forward?tip.y-source.bottom:source.top-tip.y):(forward?target.top-tip.y:tip.y-target.bottom);
return atStart?(forward?tip.x-source.right:source.left-tip.x):(forward?target.left-tip.x:tip.x-target.right);
"""


def arrow_endpoint_gap(driver, container, path, at_start=False):
    return driver.execute_script(ARROW_ENDPOINT_GAP, container, path, at_start)


@contextmanager
def serve_directory(directory):
    handler = partial(SimpleHTTPRequestHandler, directory=str(directory))
    server = ThreadingHTTPServer(("127.0.0.1", 0), handler)
    thread = Thread(target=server.serve_forever, daemon=True)
    thread.start()
    try:
        yield f"http://127.0.0.1:{server.server_port}"
    finally:
        server.shutdown()
        thread.join()
        server.server_close()


def main():
    cli = Path(sys.argv[1]).resolve()
    project = Path(sys.argv[2]).resolve()
    port_id = "port-" + "alerts::count_high::parameter:0".encode().hex()

    with tempfile.TemporaryDirectory(prefix="agentlang-viewer-e2e-") as temporary:
        temporary_path = Path(temporary)
        test_project = temporary_path / "project"
        test_source = test_project / "src"
        test_source.mkdir(parents=True)
        for name in ("alerts.al", "alerts.hum", "filters.al", "filters.hum"):
            (test_source / name).write_text(
                (project / "src" / name).read_text(encoding="utf-8"),
                encoding="utf-8",
            )
        (test_project / "AgentLang.toml").write_text(
            (project / "AgentLang.toml").read_text(encoding="utf-8"),
            encoding="utf-8",
        )
        (test_source / "audit.al").write_text(
            "agentlang 0.1;\nmodule audit;\n"
            "fn recount(xs: List<U64>) -> Nat !pure {\n"
            "    @count: Nat = alerts::count_high(xs);\n    return @count;\n}\n",
            encoding="utf-8",
        )
        html = temporary_path / "split-alerts.html"
        subprocess.run(
            [str(cli), "view", "--export", str(test_project), str(html)],
            check=True,
        )
        viewer_html = html.read_text(encoding="utf-8")
        script_marker = "</script><script>\nconst initialPresentationLayout"
        assert viewer_html.count(script_marker) == 1
        html.write_text(
            viewer_html.replace(
                script_marker,
                "</script><script>\nwindow.__viewerErrors=[]; window.addEventListener('error',event=>window.__viewerErrors.push(event.message));\nconst initialPresentationLayout",
                1,
            ),
            encoding="utf-8",
        )

        no_notes_project = temporary_path / "no-notes-project"
        no_notes_source = no_notes_project / "src"
        no_notes_source.mkdir(parents=True)
        for name in ("alerts.al", "filters.al", "audit.al"):
            (no_notes_source / name).write_text(
                (test_source / name).read_text(encoding="utf-8"),
                encoding="utf-8",
            )
        (no_notes_project / "AgentLang.toml").write_text(
            (test_project / "AgentLang.toml").read_text(encoding="utf-8"),
            encoding="utf-8",
        )
        assert not list(no_notes_source.glob("*.hum"))
        no_notes_html = temporary_path / "without-notes.html"
        subprocess.run(
            [str(cli), "view", "--export", str(no_notes_project), str(no_notes_html)],
            check=True,
        )

        downloads = temporary_path / "downloads"
        downloads.mkdir()
        options = Options()
        options.add_argument("-headless")
        options.set_preference("browser.download.folderList", 2)
        options.set_preference("browser.download.dir", str(downloads))
        options.set_preference("browser.helperApps.neverAsk.saveToDisk", "application/json")
        driver = webdriver.Firefox(options=options)
        try:
            driver.set_window_size(1280, 900)
            driver.get(html.as_uri())
            overview_nodes = driver.find_elements(
                By.CSS_SELECTOR, "[data-layout-projection='overview'][data-node]"
            )
            assert len(overview_nodes) >= 7
            assert "Description unavailable" not in driver.find_element(By.TAG_NAME, "body").text
            driver.find_element(By.CSS_SELECTOR, "button[data-set-projection='flow']").click()
            detail_node = driver.find_element(
                By.CSS_SELECTOR,
                "[data-layout-projection='flow'][data-layout-address='alerts::run::batch']",
            )
            driver.execute_script(
                "arguments[0].closest('details.function').open=true; "
                "arguments[0].closest('details.module').open=true;",
                detail_node,
            )
            wait_for(driver, lambda _browser: detail_node.is_displayed())
            detail_diagram = detail_node.find_element(
                By.XPATH, "ancestor::div[contains(@class,'graph-diagram')]"
            )
            detail_stage = detail_diagram.find_element(
                By.CSS_SELECTOR, ".graph-viewport > ol"
            )
            before_details = driver.execute_script(
                "return {stage:parseFloat(arguments[0].style.height), node:arguments[1].offsetHeight}",
                detail_stage,
                detail_node,
            )
            detail_mode_button = detail_diagram.find_element(
                By.CSS_SELECTOR, "button[data-set-mode='details']"
            )
            driver.execute_script("arguments[0].click();", detail_mode_button)
            assert detail_diagram.get_attribute("data-graph-mode") == "details"
            after_details = driver.execute_script(
                "return {stage:parseFloat(arguments[0].style.height),node:arguments[1].offsetHeight}",
                detail_stage,
                detail_node,
            )
            assert after_details["node"] > before_details["node"], (
                before_details,
                after_details,
            )
            assert after_details["stage"] > before_details["stage"], (
                before_details,
                after_details,
            )
            viewport_fit = driver.execute_script(
                "const viewport=arguments[0].closest('.graph-viewport'); "
                "return {client:viewport.clientHeight,scroll:viewport.scrollHeight}",
                detail_stage,
            )
            assert viewport_fit["scroll"] <= viewport_fit["client"] + 1, viewport_fit
            return_edge = driver.find_element(
                By.CSS_SELECTOR,
                ".project-overview svg path[data-returns-value='true']",
            )
            return_arrow_gap = arrow_endpoint_gap(
                driver,
                driver.find_element(By.CSS_SELECTOR, ".project-overview"),
                return_edge,
                at_start=True,
            )
            return_marker_ref_x = driver.execute_script(
                "const id=arguments[0].getAttribute('marker-start').match(/#([^)]*)/)[1]; "
                "return Number(document.getElementById(id).getAttribute('refX'));",
                return_edge,
            )
            assert return_marker_ref_x == 10, return_marker_ref_x
            assert abs(return_arrow_gap) <= 1, return_arrow_gap
            incoming_publish_edge = driver.find_element(
                By.CSS_SELECTOR,
                ".project-overview svg path[data-from='alerts::run'][data-to='alerts::publish']",
            )
            publish_return_edge = driver.find_element(
                By.CSS_SELECTOR,
                ".project-overview svg path[data-from='alerts::publish'][data-to='alerts::count_high'][data-returns-value='true']",
            )
            overview = driver.find_element(By.CSS_SELECTOR, ".project-overview")
            incoming_publish_gap = arrow_endpoint_gap(driver, overview, incoming_publish_edge)
            publish_return_gap = arrow_endpoint_gap(
                driver, overview, publish_return_edge, at_start=True
            )
            assert abs(incoming_publish_gap) <= 1, incoming_publish_gap
            assert abs(publish_return_gap) <= 1, publish_return_gap
            arrow_tip_distance = driver.execute_script(
                """
                const tip=(path,atStart)=>{
                  const point=path.getPointAtLength(atStart?0:path.getTotalLength());
                  const svgPoint=path.ownerSVGElement.createSVGPoint();
                  svgPoint.x=point.x; svgPoint.y=point.y;
                  const screen=svgPoint.matrixTransform(path.getScreenCTM());
                  return {x:screen.x,y:screen.y};
                };
                const incoming=tip(arguments[0],false);
                const returning=tip(arguments[1],true);
                return {distance:Math.hypot(incoming.x-returning.x,incoming.y-returning.y),incomingY:incoming.y,returningY:returning.y};
                """,
                incoming_publish_edge,
                publish_return_edge,
            )
            assert arrow_tip_distance["distance"] >= 16, arrow_tip_distance
            assert arrow_tip_distance["incomingY"] < arrow_tip_distance["returningY"], arrow_tip_distance
            edge_layer = driver.execute_script(
                "return Number(getComputedStyle(arguments[0]).zIndex)", return_edge.find_element(By.XPATH, "..")
            )
            card_layer = driver.execute_script(
                "return Number(getComputedStyle(arguments[0]).zIndex)", overview_nodes[0]
            )
            assert edge_layer > card_layer, (edge_layer, card_layer)
            entry = driver.find_element(
                By.CSS_SELECTOR,
                "[data-layout-projection='overview'][data-node='alerts::run'] button[data-select-node]",
            )
            press_enter(driver, entry)
            run_anchor = "function-616c65727473-72756e"
            wait_for(
                driver,
                lambda browser: browser.execute_script("return location.hash.slice(1)")
                == run_anchor,
            )
            publish_node = driver.find_element(
                By.CSS_SELECTOR,
                "[data-layout-projection='overview'][data-node='alerts::publish'] button[data-select-node]",
            )
            publish_node.click()
            publish_anchor = "function-616c65727473-7075626c697368"
            wait_for(
                driver,
                lambda browser: browser.execute_script("return location.hash.slice(1)")
                == publish_anchor,
            )
            count_call = driver.find_element(
                By.CSS_SELECTOR, "button[data-drill-target='function-616c65727473-636f756e745f68696768']"
            )
            count_call.send_keys(Keys.ENTER)
            count_anchor = "function-616c65727473-636f756e745f68696768"
            wait_for(
                driver,
                lambda browser: browser.execute_script("return location.hash.slice(1)")
                == count_anchor,
            )
            set_diagram_mode(driver, "details")
            high_link = driver.find_element(
                By.CSS_SELECTOR, "a[data-callback-link='filters::high']"
            )
            high_link.click()
            filter_anchor = "function-66696c74657273-68696768"
            wait_for(
                driver,
                lambda browser: browser.execute_script("return location.hash.slice(1)")
                == filter_anchor,
            )
            threshold_node = driver.find_element(
                By.CSS_SELECTOR,
                "[data-layout-projection='flow'] [data-select-node='filters::high::above']",
            )
            threshold_node.click()
            source_button = wait_for(
                driver,
                lambda browser: browser.find_element(By.ID, "inspector-show-source"),
            )
            assert source_button.is_displayed()
            source_button.click()
            source_code = driver.find_element(By.CSS_SELECTOR, "#inspector-source code")
            wait_for(driver, lambda browser: source_code.is_displayed())
            assert source_code.text == "@above: Bool = core::gt(x, 10u64);"
            assert source_button.get_attribute("aria-expanded") == "true"
            flow_diagram = threshold_node.find_element(By.XPATH, "ancestor::div[contains(@class,'graph-diagram')]")
            function_scope = threshold_node.find_element(By.XPATH, "ancestor::details[contains(@class,'function')]")
            data_diagram = function_scope.find_element(
                By.CSS_SELECTOR, ".graph-diagram[data-diagram-projection='data']"
            )
            set_diagram_mode(driver, "details")
            assert flow_diagram.get_attribute("data-graph-mode") == "details"
            assert data_diagram.get_attribute("data-graph-mode") == "prose"
            inspector_details = driver.execute_script(
                "return {mode:document.body.dataset.mode,route:location.hash,flow:arguments[0].dataset.graphMode,data:arguments[1].dataset.graphMode,selected:document.querySelector('button[data-select-node][aria-pressed=true]')?.closest('.graph-diagram')?.dataset.graphMode,hidden:document.getElementById('inspector-technical').hidden}",
                flow_diagram,
                data_diagram,
            )
            assert driver.find_element(By.ID, "inspector-technical").is_displayed(), inspector_details
            set_diagram_mode(driver, "prose")
            assert not driver.find_element(By.ID, "inspector-technical").is_displayed()
            driver.set_window_size(700, 850)
            flow_viewport = flow_diagram.find_element(By.CSS_SELECTOR, ".graph-viewport")
            wait_for(
                driver,
                lambda _browser: flow_viewport.get_property("scrollWidth")
                <= flow_viewport.get_property("clientWidth") + 1,
            )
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
            assert driver.execute_script(
                "return document.querySelector('details.module > summary .prose').textContent.trim()"
            ) == "Подсчёт и публикация"
            assert driver.execute_script(
                "return document.querySelector('details.function > summary .prose').textContent.trim()"
            ) == "Подсчитать значения выше порога"
            assert (
                driver.find_element(
                    By.CSS_SELECTOR, "button[data-set-projection='data']"
                ).get_attribute("aria-pressed")
                == "true"
            )
            outline = driver.find_element(By.CSS_SELECTOR, "nav[aria-label='Text outline']")
            outline_summary = outline.find_element(By.CSS_SELECTOR, "details > summary")
            outline_summary.send_keys(Keys.ENTER)
            wait_for(
                driver,
                lambda browser: browser.execute_script(
                    "return document.querySelector('#graph-text-outline > details').open"
                ),
            )
            assert driver.execute_script("return history.state.outlineOpen") is True
            outline_entry = wait_for(
                driver,
                lambda browser: browser.find_element(
                    By.CSS_SELECTOR, "[data-outline-address='alerts::run::report']"
                ),
            )
            data_node = driver.find_element(
                By.CSS_SELECTOR,
                "[data-layout-projection='data'][data-layout-address='alerts::run::report']",
            )
            outline_label = outline_entry.find_element(By.CSS_SELECTOR, ".prose").text
            graph_label = driver.execute_script(
                "return arguments[0].querySelector(':scope > button[data-select-node]').textContent.trim()",
                data_node,
            )
            assert outline_label == graph_label, f"outline={outline_label!r}, graph={graph_label!r}"
            assert "alerts::run::report" not in outline_entry.find_element(
                By.CSS_SELECTOR, ".prose"
            ).text
            outline_entry.send_keys(Keys.ENTER)
            expected_outline_target = outline_entry.get_attribute("data-outline-target")
            wait_for(
                driver,
                lambda browser: browser.execute_script("return location.hash.slice(1)")
                == expected_outline_target,
            )
            assert driver.execute_script("return history.state.outlineOpen") is True
            driver.set_window_size(700, 500)
            zoom_in = driver.find_element(By.ID, "graph-zoom-in")
            zoom_in.click()
            zoom_in.click()
            wait_for(
                driver,
                lambda browser: browser.execute_script("return document.body.dataset.graphZoom")
                == "1.5",
            )
            stage = data_node.find_element(By.XPATH, "ancestor::div[@data-layout-stage]")
            driver.execute_script("arguments[0].scrollLeft=80; arguments[0].scrollTop=30;", stage)
            saved_pan = driver.execute_script(
                "return {left:arguments[0].scrollLeft,top:arguments[0].scrollTop, key:arguments[0].closest('details.function').querySelector(':scope > .function-anchor').id+':'+arguments[0].dataset.layoutStage}",
                stage,
            )
            scroll_extent = driver.execute_script(
                "return {left:arguments[0].scrollWidth-arguments[0].clientWidth,top:arguments[0].scrollHeight-arguments[0].clientHeight}",
                stage,
            )
            assert 0 <= saved_pan["left"] <= scroll_extent["left"]
            assert 0 <= saved_pan["top"] <= scroll_extent["top"]
            other_node = driver.find_element(
                By.CSS_SELECTOR,
                "[data-layout-projection='data'][data-layout-address='alerts::run::batch'] button[data-select-node]",
            )
            driver.execute_script("arguments[0].click()", other_node)
            selection_before_navigation = driver.execute_script(
                "return document.querySelector('button[data-select-node][aria-pressed=true]').closest('[data-node]').id"
            )
            count_outline = outline.find_element(
                By.CSS_SELECTOR, "[data-outline-address='alerts::count_high']"
            )
            count_outline.send_keys(Keys.ENTER)
            wait_for(
                driver,
                lambda browser: browser.execute_script("return location.hash.slice(1)")
                == count_outline.get_attribute("data-outline-target"),
            )
            driver.find_element(By.ID, "graph-back").click()
            wait_for(
                driver,
                lambda browser: browser.execute_script("return location.hash.slice(1)")
                == expected_outline_target,
            )
            restored_view = driver.execute_script(
                "const stage=arguments[0]; const key=arguments[1]; return {zoom:history.state.zoom,pan:history.state.pan[key],selection:history.state.selectedAnchor,left:stage.scrollLeft,top:stage.scrollTop}",
                stage,
                saved_pan["key"],
            )
            assert restored_view == {
                "zoom": 1.5,
                "pan": {"left": saved_pan["left"], "top": saved_pan["top"]},
                "selection": selection_before_navigation,
                "left": saved_pan["left"],
                "top": saved_pan["top"],
            }, repr(restored_view)
            assert driver.execute_script(
                "return document.querySelector('button[data-select-node][aria-pressed=true]').closest('[data-node]').id"
            ) == selection_before_navigation
            set_diagram_mode(driver, "details")
            outline_entry = driver.find_element(
                By.CSS_SELECTOR, "[data-outline-address='alerts::run::report']"
            )
            assert "alerts::run::report" in outline_entry.text
            port_button = driver.find_element(
                By.CSS_SELECTOR,
                "button[data-select-port='alerts::count_high::parameter:0']",
            )
            driver.execute_script(
                "arguments[0].closest('details.function').open=true; arguments[0].closest('details.module').open=true;",
                port_button,
            )
            port_diagram = port_button.find_element(
                By.XPATH, "ancestor::div[contains(@class,'graph-diagram')]"
            )
            port_details_button = port_diagram.find_element(
                By.CSS_SELECTOR, "button[data-set-mode='details']"
            )
            port_details_button.click()
            port_button.click()
            port_mode_prose = port_diagram.find_element(
                By.CSS_SELECTOR, "button[data-set-mode='prose']"
            )
            port_mode_prose.click()
            assert port_button.get_attribute("aria-pressed") == "true"
            technical = driver.find_element(By.ID, "inspector-technical")
            assert not technical.is_displayed()
            port_details_button.click()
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
            projection_mode = driver.execute_script(
                "const anchor=location.hash.slice(1); const target=document.getElementById(anchor); return {mode:document.body.dataset.mode,projection:document.body.dataset.projection,anchor,flow:target?.closest('details.function')?.querySelector('.graph-diagram[data-diagram-projection=flow]')?.dataset.graphMode,data:target?.closest('details.function')?.querySelector('.graph-diagram[data-diagram-projection=data]')?.dataset.graphMode}"
            )
            assert projection_mode["mode"] == "details", projection_mode
            driver.find_element(
                By.CSS_SELECTOR, "button[data-set-projection='data']"
            ).click()
            port_mode_prose.click()
            assert not technical.is_displayed()

            function_scope = driver.execute_script(
                "return arguments[0].closest('details.function')", port_button
            )
            function_summary = function_scope.find_element(By.CSS_SELECTOR, ":scope > summary")
            function_summary.send_keys(Keys.ENTER)
            function_note = driver.execute_script(
                "return {title:arguments[0].querySelector(':scope > .prose').textContent.trim(),rationale:arguments[0].querySelector(':scope > small.prose').textContent.trim()}",
                function_summary,
            )
            inspector_title = driver.find_element(By.ID, "inspector-title")
            inspector_rationale = driver.find_element(By.ID, "inspector-rationale")
            assert inspector_title.text == function_note["title"]
            assert inspector_rationale.text == function_note["rationale"]
            assert not technical.is_displayed()
            driver.execute_script("arguments[0].open=true; arguments[0].closest('details.module').open=true;", function_scope)
            function_diagram = function_scope.find_element(
                By.CSS_SELECTOR, ".graph-diagram[data-diagram-projection='data']"
            )
            function_mode_details = function_diagram.find_element(
                By.CSS_SELECTOR, "button[data-set-mode='details']"
            )
            function_mode_prose = function_diagram.find_element(
                By.CSS_SELECTOR, "button[data-set-mode='prose']"
            )
            function_mode_details.click()
            wait_for(driver, lambda _browser: technical.is_displayed())
            assert "U64" in technical.text
            function_mode_prose.click()
            assert not technical.is_displayed()
            node_button = driver.execute_script(
                "return [...arguments[0].querySelectorAll('button[data-select-node]')].find(button=>button.getClientRects().length)",
                function_scope,
            )
            assert node_button
            node_note = node_button.get_attribute("data-selection-rationale")
            node_label = driver.execute_script(
                "return arguments[0].textContent.trim()", node_button
            )
            node_button.send_keys(Keys.SPACE)
            assert inspector_title.text == node_label
            assert inspector_rationale.text == node_note
            assert not technical.is_displayed()
            set_diagram_mode(driver, "details")
            wait_for(driver, lambda _browser: technical.is_displayed())
            assert "inputs:" in technical.text
            module_scope = function_scope.find_element(By.XPATH, "..")
            module_summary = module_scope.find_element(By.CSS_SELECTOR, ":scope > summary")
            module_summary.send_keys(Keys.ENTER)
            module_note = driver.execute_script(
                "return {title:arguments[0].querySelector(':scope > .prose').textContent.trim(),rationale:arguments[0].querySelector(':scope > small.prose').textContent.trim()}",
                module_summary,
            )
            assert inspector_title.text == module_note["title"]
            assert inspector_rationale.text == module_note["rationale"]
            driver.execute_script("arguments[0].open=true;", module_scope)
            set_diagram_mode(driver, "prose")
            assert not technical.is_displayed()
            set_diagram_mode(driver, "details")
            assert technical.is_displayed()

            load_anchor = driver.execute_script(
                "const fn=[...document.querySelectorAll('details.function')].find(scope=>scope.querySelector(':scope > summary > code.technical')?.textContent.trim()==='alerts::load'); return fn?.querySelector(':scope > .function-anchor')?.id"
            )
            run_anchor = driver.execute_script(
                "const fn=[...document.querySelectorAll('details.function')].find(scope=>scope.querySelector(':scope > summary > code.technical')?.textContent.trim()==='alerts::run'); return fn?.querySelector(':scope > .function-anchor')?.id"
            )
            assert run_anchor
            driver.get(f"{html.as_uri()}?external#{quote(run_anchor)}")
            wait_for(
                driver,
                lambda browser: browser.execute_script(
                    "return location.hash.slice(1)"
                )
                == run_anchor,
            )
            load_link = wait_for(
                driver,
                lambda browser: browser.find_element(
                    By.CSS_SELECTOR, "a[data-call-link='alerts::load']"
                ),
            )
            load_call_anchor = driver.execute_script(
                "return arguments[0].closest('[data-node]').id", load_link
            )
            load_call_button = driver.execute_script(
                "return arguments[0].closest('[data-node]').querySelector(':scope > button[data-select-node]')",
                load_link,
            )
            load_call_button.send_keys(Keys.ENTER)
            wait_for(
                driver,
                lambda browser: browser.execute_script(
                    "return location.hash.slice(1)"
                )
                == load_anchor,
            )
            external_route = driver.execute_script("return history.state.routeAnchors")
            assert external_route == [load_call_anchor, load_anchor]
            load_scope = driver.execute_script(
                "return document.getElementById(arguments[0]).closest('details.function')",
                load_anchor,
            )
            technical = driver.find_element(By.ID, "inspector-technical")
            assert not load_scope.find_elements(By.CSS_SELECTOR, ":scope > ol.flow")
            assert driver.find_element(By.ID, "inspector-title").text.startswith(
                "Получить данные из «samples»"
            )
            assert driver.execute_script("return document.body.dataset.mode") == "prose"
            external_contract = load_scope.text
            assert "Читает ресурс «samples»" in external_contract
            assert "Провайдер не привязан" in external_contract
            assert "поставщик не указан" in external_contract
            assert not technical.is_displayed()
            module_anchor = driver.execute_script(
                "return document.getElementById(arguments[0]).closest('details.module')?.querySelector(':scope > .module-anchor')?.id",
                load_anchor,
            )
            assert module_anchor
            up = driver.find_element(By.ID, "graph-up")
            assert up.get_attribute("data-target") == module_anchor
            up.send_keys(Keys.ENTER)
            wait_for(
                driver,
                lambda browser: browser.execute_script(
                    "return location.hash.slice(1)"
                )
                == module_anchor,
            )
            assert driver.execute_script(
                "return {index:history.state.routeIndex,anchors:history.state.routeAnchors}"
            ) == {
                "index": 2,
                "anchors": [load_call_anchor, load_anchor, module_anchor],
            }

            driver.get(no_notes_html.as_uri())
            note_free_labels = driver.execute_script(
                "return {modules:[...document.querySelectorAll('details.module')].map(scope=>scope.querySelector(':scope > summary > .prose').textContent.trim()),functions:[...document.querySelectorAll('details.function')].map(scope=>scope.querySelector(':scope > summary > .prose').textContent.trim())}"
            )
            assert len(note_free_labels["modules"]) == 3
            assert all("Автоматическое описание" in label for label in note_free_labels["modules"])
            assert note_free_labels["functions"]
            assert all(
                "Автоматическое описание" in label
                for label in note_free_labels["functions"]
            )
            assert all(label != "Функция программы" for label in note_free_labels["functions"])
            run_summary = driver.execute_script(
                "const fn=[...document.querySelectorAll('details.function')].find(scope=>scope.querySelector(':scope > summary > code.technical')?.textContent.trim()==='alerts::run'); return fn?.querySelector(':scope > summary')"
            )
            run_scope = driver.execute_script(
                "return arguments[0].closest('details.function')", run_summary
            )
            module_scope = run_scope.find_element(By.XPATH, "..")
            module_scope.find_element(By.CSS_SELECTOR, ":scope > summary").send_keys(Keys.ENTER)
            run_summary.send_keys(Keys.ENTER)
            run_title = driver.find_element(By.ID, "inspector-title").text
            assert run_title.startswith(
                "Обработать результат вызова; Передать управление связанной функции"
            ), run_title
            run_rationale = driver.find_element(By.ID, "inspector-rationale").text
            assert run_rationale.startswith(
                "Количество параметров: 0; возвращает значение; объявлено эффектов: 2."
            )
            assert "Графовых шагов: 2." in run_rationale
            technical = driver.find_element(By.ID, "inspector-technical")
            assert not technical.is_displayed()
            diagram_mode_button(driver, "details").send_keys(Keys.ENTER)
            wait_for(driver, lambda _browser: technical.is_displayed())
            assert "fn run()" in technical.text

            driver.get(html.as_uri())
            set_diagram_mode(driver, "details")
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
            port_diagram = port.find_element(
                By.XPATH, "ancestor::div[contains(@class,'graph-diagram')]"
            )
            port_diagram.find_element(
                By.CSS_SELECTOR, "button[data-set-mode='details']"
            ).click()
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
            set_diagram_mode(driver, "details")
            publish_link = wait_for(
                driver,
                lambda browser: browser.find_element(
                    By.CSS_SELECTOR, "a[data-callback-link='alerts::publish']"
                ),
            )
            publish_anchor = publish_link.get_attribute("href").split("#", 1)[1]
            publish_diagram = publish_link.find_element(
                By.XPATH, "ancestor::div[contains(@class,'graph-diagram')]"
            )
            publish_diagram.find_element(
                By.CSS_SELECTOR, "button[data-set-mode='details']"
            ).click()
            publish_link.send_keys(Keys.ENTER)
            wait_for(
                driver,
                lambda browser: browser.execute_script(
                    "return location.hash.slice(1)"
                )
                == publish_anchor,
            )
            count_link = wait_for(
                driver,
                lambda browser: browser.find_element(
                    By.CSS_SELECTOR, "a[data-call-link='alerts::count_high']"
                ),
            )
            count_high_anchor = count_link.get_attribute("href").split("#", 1)[1]
            node_button = driver.execute_script(
                "return arguments[0].closest('[data-node]').querySelector(':scope > button[data-select-node]')",
                count_link,
            )
            driver.execute_script(
                "arguments[0].scrollIntoView({block:'center'}); arguments[0].focus({preventScroll:true});",
                node_button,
            )
            node_button.send_keys(Keys.ENTER)
            wait_for(
                driver,
                lambda browser: browser.execute_script(
                    "return location.hash.slice(1)"
                )
                == count_high_anchor,
            )
            filter_link = wait_for(
                driver,
                lambda browser: browser.find_element(
                    By.CSS_SELECTOR, "a[data-callback-link='filters::high']"
                ),
            )
            filter_anchor = filter_link.get_attribute("href").split("#", 1)[1]
            driver.execute_script(
                "arguments[0].scrollIntoView({block:'center'});", filter_link
            )
            filter_diagram = filter_link.find_element(
                By.XPATH, "ancestor::div[contains(@class,'graph-diagram')]"
            )
            filter_diagram.find_element(
                By.CSS_SELECTOR, "button[data-set-mode='details']"
            ).click()
            filter_link.send_keys(Keys.ENTER)
            wait_for(
                driver,
                lambda browser: browser.execute_script(
                    "return location.hash.slice(1)"
                )
                == filter_anchor,
            )
            route = driver.execute_script(
                "return {anchor:history.state.anchor,index:history.state.routeIndex,anchors:history.state.routeAnchors,filterCallerScroll:history.state.routeViews[2].scrollY}"
            )
            assert route["anchor"] == filter_anchor
            assert route["index"] == 3
            assert len(route["anchors"]) == 4
            assert route["filterCallerScroll"] > 0
            count_high_filter_call_anchor = route["anchors"][2]

            driver.refresh()
            wait_for(
                driver,
                lambda browser: browser.execute_script(
                    "return location.hash.slice(1)"
                )
                == filter_anchor,
            )
            restored = driver.execute_script(
                "return {index:history.state.routeIndex,anchors:history.state.routeAnchors,backDisabled:document.getElementById('graph-back').disabled,errors:window.__viewerErrors,stackValid:hasRouteHistoryState(history.state)}"
            )
            assert restored["index"] == 3
            assert len(restored["anchors"]) == 4
            assert restored["stackValid"], restored
            assert restored["errors"] == [], restored
            assert not restored["backDisabled"], restored
            assert driver.execute_script("return document.body.dataset.mode") == "prose"

            press_enter(driver, driver.find_element(By.ID, "graph-back"))
            wait_for(
                driver,
                lambda browser: browser.execute_script(
                    "return location.hash.slice(1)"
                )
                == count_high_filter_call_anchor,
            )
            wait_for(
                driver,
                lambda browser: abs(
                    browser.execute_script("return window.scrollY")
                    - route["filterCallerScroll"]
                )
                <= 1,
            )
            assert driver.find_element(By.ID, "graph-forward").get_attribute("disabled") is None
            diagram_mode_button(driver, "details").send_keys(Keys.ENTER)
            assert driver.execute_script("return document.body.dataset.mode") == "details"
            press_enter(driver, driver.find_element(By.ID, "graph-forward"))
            wait_for(
                driver,
                lambda browser: browser.execute_script(
                    "return location.hash.slice(1)"
                )
                == filter_anchor,
            )
            assert driver.execute_script("return document.body.dataset.mode") == "prose"
            driver.execute_script(
                "document.getElementById(arguments[0]).remove()", filter_anchor
            )
            press_enter(driver, driver.find_element(By.ID, "graph-back"))
            wait_for(
                driver,
                lambda browser: browser.execute_script(
                    "return location.hash.slice(1)"
                )
                == count_high_filter_call_anchor,
            )
            press_enter(driver, driver.find_element(By.ID, "graph-forward"))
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

            driver.refresh()
            wait_for(
                driver,
                lambda browser: browser.execute_script(
                    "return location.hash.slice(1)"
                )
                == filter_anchor,
            )
            recount_anchor = driver.execute_script(
                "const fn=[...document.querySelectorAll('details.function')].find(scope=>scope.querySelector(':scope > summary > code.technical')?.textContent.trim()==='audit::recount'); return fn?.querySelector(':scope > .function-anchor')?.id"
            )
            assert recount_anchor
            driver.get(f"{html.as_uri()}?caller=alternate#{quote(recount_anchor)}")
            wait_for(
                driver,
                lambda browser: browser.execute_script(
                    "return location.hash.slice(1)"
                )
                == recount_anchor,
            )
            assert driver.execute_script("return document.body.dataset.mode") == "prose"
            assert driver.find_element(By.ID, "inspector-title").text.startswith(
                "Передать управление связанной функции"
            )
            assert not driver.find_element(By.ID, "inspector-technical").is_displayed()
            set_diagram_mode(driver, "details")
            recount_scope = driver.execute_script(
                "return document.getElementById(arguments[0]).closest('details.function')",
                recount_anchor,
            )
            alternate_link = recount_scope.find_element(
                By.CSS_SELECTOR, "a[data-call-link='alerts::count_high']"
            )
            alternate_caller_anchor = driver.execute_script(
                "return arguments[0].closest('[data-node]').id", alternate_link
            )
            alternate_button = driver.execute_script(
                "return arguments[0].closest('[data-node]').querySelector(':scope > button[data-select-node]')",
                alternate_link,
            )
            alternate_button.send_keys(Keys.ENTER)
            wait_for(
                driver,
                lambda browser: browser.execute_script(
                    "return location.hash.slice(1)"
                )
                == count_high_anchor,
            )
            alternate_route = driver.execute_script(
                "return {index:history.state.routeIndex,anchors:history.state.routeAnchors}"
            )
            assert alternate_route["index"] == 1
            assert alternate_route["anchors"] == [
                alternate_caller_anchor,
                count_high_anchor,
            ]
            press_enter(driver, driver.find_element(By.ID, "graph-back"))
            wait_for(
                driver,
                lambda browser: browser.execute_script(
                    "return location.hash.slice(1)"
                )
                == alternate_caller_anchor,
            )
            press_enter(driver, driver.find_element(By.ID, "graph-forward"))
            wait_for(
                driver,
                lambda browser: browser.execute_script(
                    "return location.hash.slice(1)"
                )
                == count_high_anchor,
            )
            breadcrumbs = driver.find_elements(
                By.CSS_SELECTOR, "#graph-breadcrumbs button"
            )
            assert len(breadcrumbs) == 2
            breadcrumb_labels = driver.execute_script(
                """
                return arguments[0].map(anchor => {
                  const target=document.getElementById(anchor);
                  const node=target?.matches('[data-node]')?target:target?.closest('[data-node]');
                  const nodeButton=node?.querySelector(':scope > button[data-select-node]');
                  if(nodeButton)return nodeButton.textContent.trim();
                  return target?.closest('details.function,details.module')
                    ?.querySelector(':scope > summary .prose')?.textContent.trim()??'';
                });
                """,
                [alternate_caller_anchor, count_high_anchor],
            )
            assert [button.text.strip() for button in breadcrumbs] == breadcrumb_labels
            assert breadcrumbs[0].is_enabled()
            breadcrumbs[0].send_keys(Keys.ENTER)
            wait_for(
                driver,
                lambda browser: browser.execute_script(
                    "return location.hash.slice(1)"
                )
                == alternate_caller_anchor,
            )
            assert driver.execute_script(
                "return document.activeElement.closest('[data-node]')?.id"
            ) == alternate_caller_anchor
            assert driver.find_elements(
                By.CSS_SELECTOR, "#graph-breadcrumbs button"
            )[0].get_attribute("disabled") is not None
            up = driver.find_element(By.ID, "graph-up")
            assert up.is_enabled()
            assert up.get_attribute("data-target") == recount_anchor
            up.send_keys(Keys.ENTER)
            wait_for(
                driver,
                lambda browser: browser.execute_script(
                    "return location.hash.slice(1)"
                )
                == recount_anchor,
            )
            assert driver.execute_script(
                "return document.activeElement.closest('details.function')?.querySelector(':scope > .function-anchor')?.id"
            ) == recount_anchor
            up_route = driver.execute_script(
                "return {index:history.state.routeIndex,anchors:history.state.routeAnchors}"
            )
            assert up_route == {
                "index": 1,
                "anchors": [alternate_caller_anchor, recount_anchor],
            }

            overview_node = driver.find_element(
                By.CSS_SELECTOR,
                "[data-layout-projection='overview'][data-layout-address='alerts::run']",
            )
            overview_handle = overview_node.find_element(
                By.CSS_SELECTOR, "button[data-layout-handle]"
            )
            driver.execute_script("arguments[0].scrollIntoView({block:'center'});", overview_handle)
            overview_x = int(overview_node.get_attribute("data-layout-x"))
            overview_y = int(overview_node.get_attribute("data-layout-y"))
            overview_handle.send_keys(Keys.ARROW_RIGHT)
            wait_for(
                driver,
                lambda browser: browser.execute_script(
                    "return arguments[0].dataset.layoutX", overview_node
                )
                == str(overview_x + 12),
            )
            driver.find_element(By.CSS_SELECTOR, "button[data-set-projection='flow']").click()
            flow_node = driver.find_element(
                By.CSS_SELECTOR,
                "[data-layout-projection='flow'][data-layout-address='alerts::run::batch']",
            )
            driver.execute_script(
                "arguments[0].closest('details.function').open=true; "
                "arguments[0].closest('details.module').open=true;",
                flow_node,
            )
            driver.set_window_size(1280, 900)
            flow_handle = flow_node.find_element(By.CSS_SELECTOR, "button[data-layout-handle]")
            flow_edge = driver.find_element(
                By.CSS_SELECTOR,
                "svg[data-graph-projection='flow'] path[data-from='alerts::run::batch'][data-to='alerts::run::report']",
            )
            flow_diagram = flow_node.find_element(
                By.XPATH, "ancestor::div[contains(@class,'graph-diagram')]"
            )
            arrow_gaps = [
                (
                    path.get_attribute("data-from"),
                    path.get_attribute("data-to"),
                    arrow_endpoint_gap(driver, flow_diagram, path),
                )
                for path in flow_diagram.find_elements(
                    By.CSS_SELECTOR, "path.graph-edge[marker-end]"
                )
                if path.get_attribute("hidden") is None
            ]
            assert arrow_gaps and all(abs(gap) <= 1 for _source, _target, gap in arrow_gaps), arrow_gaps
            flow_edge_before_move = driver.execute_script(
                "return arguments[0].getAttribute('d')", flow_edge
            )
            assert flow_edge_before_move
            driver.execute_script("arguments[0].scrollIntoView({block:'center'});", flow_handle)
            flow_x = int(flow_node.get_attribute("data-layout-x"))
            flow_handle.send_keys(Keys.ARROW_RIGHT)
            wait_for(
                driver,
                lambda browser: browser.execute_script(
                    "return arguments[0].dataset.layoutX", flow_node
                )
                == str(flow_x + 12),
            )
            flow_y = int(flow_node.get_attribute("data-layout-y"))
            ActionChains(driver).click_and_hold(flow_handle).move_by_offset(36, 24).release().perform()
            wait_for(
                driver,
                lambda browser: browser.execute_script(
                    "return arguments[0].dataset.layoutX + ',' + arguments[0].dataset.layoutY",
                    flow_node,
                )
                == f"{flow_x + 48},{flow_y + 24}",
            )
            wait_for(
                driver,
                lambda browser: browser.execute_script(
                    "return arguments[0].getAttribute('d')", flow_edge
                )
                != flow_edge_before_move,
            )
            driver.find_element(By.CSS_SELECTOR, "button[data-set-projection='data']").click()
            data_node = driver.find_element(
                By.CSS_SELECTOR,
                "[data-layout-projection='data'][data-layout-address='alerts::run::batch']",
            )
            data_handle = data_node.find_element(By.CSS_SELECTOR, "button[data-layout-handle]")
            driver.execute_script("arguments[0].scrollIntoView({block:'center'});", data_handle)
            data_y = int(data_node.get_attribute("data-layout-y"))
            data_handle.send_keys(Keys.ARROW_DOWN)
            wait_for(
                driver,
                lambda browser: browser.execute_script(
                    "return arguments[0].dataset.layoutY", data_node
                )
                == str(data_y + 12),
            )
            driver.find_element(By.ID, "save-presentation-layout").click()
            wait_for(
                driver,
                lambda browser: browser.find_element(By.ID, "layout-save-status").text
                == "Presentation layout download started.",
            )
            layout_file = wait_for(
                driver,
                lambda _browser: next(downloads.glob("agentlang-presentation.json"), None),
            )
            layout = json.loads(layout_file.read_text(encoding="utf-8"))
            assert layout["schema"] == 1
            assert layout["positions"]["overview"]["alerts::run"] == {
                "x": overview_x + 12,
                "y": overview_y,
            }
            assert layout["positions"]["flow"]["alerts::run::batch"] == {
                "x": flow_x + 48,
                "y": flow_y + 24,
            }
            assert layout["positions"]["data"]["alerts::run::batch"]["y"] == data_y + 12
            restored_html = temporary_path / "restored-layout.html"
            subprocess.run(
                [
                    str(cli),
                    "view",
                    "--export",
                    str(test_project),
                    str(restored_html),
                    "--layout",
                    str(layout_file),
                ],
                check=True,
            )
            restored_page = restored_html.read_text(encoding="utf-8")
            assert (
                'data-layout-projection="flow" data-layout-address="alerts::run::batch" '
                f'data-layout-x="{flow_x + 48}" data-layout-y="{flow_y + 24}"'
            ) in restored_page
            with serve_directory(temporary_path) as static_base:
                driver.get(f"{static_base}/{restored_html.name}")
                assert driver.find_element(By.ID, "save-presentation-layout").is_displayed()

            server = subprocess.Popen(
                [str(cli), "view", str(test_project)],
                stdout=subprocess.PIPE,
                text=True,
            )
            try:
                live_url = server.stdout.readline().strip().split(" ", 2)[-1]
                assert live_url.startswith("http://127.0.0.1:"), live_url
                driver.get(live_url)
                assert not driver.find_element(By.ID, "save-presentation-layout").is_displayed()
                live_sidecar = test_project / "agentlang-presentation.json"
                assert not live_sidecar.exists()
                live_node = driver.find_element(
                    By.CSS_SELECTOR,
                    "[data-layout-projection='flow'][data-layout-address='alerts::run::batch']",
                )
                driver.execute_script(
                    "arguments[0].closest('details.function').open=true; "
                    "arguments[0].closest('details.module').open=true;",
                    live_node,
                )
                live_handle = live_node.find_element(By.CSS_SELECTOR, "button[data-layout-handle]")
                driver.execute_script("arguments[0].scrollIntoView({block:'center'});", live_handle)
                live_x = int(live_node.get_attribute("data-layout-x"))
                live_handle.send_keys(Keys.ARROW_RIGHT)
                expected_x = live_x + 12

                def saved_live_layout(_browser):
                    if not live_sidecar.exists():
                        return False
                    saved = json.loads(live_sidecar.read_text(encoding="utf-8"))
                    return (
                        saved["positions"]["flow"].get("alerts::run::batch", {}).get("x")
                        == expected_x
                        and _browser.find_element(By.ID, "layout-save-status").text
                        == "Раскладка сохранена."
                    )

                wait_for(driver, saved_live_layout)
                driver.refresh()
                restored_live_node = driver.find_element(
                    By.CSS_SELECTOR,
                    "[data-layout-projection='flow'][data-layout-address='alerts::run::batch']",
                )
                actual_x = restored_live_node.get_attribute("data-layout-x")
                assert actual_x == str(expected_x), (
                    f"expected saved x={expected_x}, rendered x={actual_x}, "
                    f"layout={live_sidecar.read_text(encoding='utf-8')}"
                )
            finally:
                server.terminate()
                server.wait(timeout=5)
            print(
                "viewer e2e: mode visibility and selection across projection switch; "
                "run→publish→count_high→filters::high plus alternate caller; "
                "typed-port search/disclosure restoration, node/function/module inspector mode gates, "
                "contract-only external declaration, keyboard drill-down and breadcrumb/Up focus restoration, "
                "new-module/missing-note handling, "
                "viewport/stale-route restoration, narrow layout, reload, Back/Forward, and "
                "independent pointer and keyboard graph moves with presentation-sidecar download/reload passed"
            )
        finally:
            driver.quit()


if __name__ == "__main__":
    main()
