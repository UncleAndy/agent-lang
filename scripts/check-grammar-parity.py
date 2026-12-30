#!/usr/bin/env python3
"""Compare the published Lark grammar with the executable AgentLang parser."""

from __future__ import annotations

import argparse
import subprocess
import tempfile
from pathlib import Path

from lark import Lark
from lark.exceptions import UnexpectedInput


def main() -> int:
    arguments = argparse.ArgumentParser()
    arguments.add_argument("--al", required=True, type=Path)
    arguments.add_argument("--repo", required=True, type=Path)
    options = arguments.parse_args()
    repo = options.repo.resolve()
    grammar = (repo / "docs/v0.1/agentlang.lark").read_text(encoding="utf-8")
    parser = Lark(grammar, parser="lalr")
    grammar_02 = (repo / "docs/v0.2/agentlang.lark").read_text(encoding="utf-8")
    parser_02 = Lark(grammar_02, parser="lalr")

    examples = repo / "docs/v0.1/examples"
    baseline = [examples / name for name in ("alerts.al", "euclid.al", "order.al", "peak.al")]
    for path in baseline:
        source = path.read_text(encoding="utf-8")
        parser.parse(source)
        check_cli(options.al, path, accepted=True)

    split_root = repo / "examples/split-alerts"
    split_sources = sorted((split_root / "src").glob("*.al"))
    for path in split_sources:
        parser.parse(path.read_text(encoding="utf-8"))
    check_cli(options.al, split_root, accepted=True)

    v02_examples = [repo / "docs/v0.2/examples/domains.al"]
    for path in v02_examples:
        source = path.read_text(encoding="utf-8")
        parser_02.parse(source)
        check_cli(options.al, path, accepted=True)

    v01_domain_mutation = v02_examples[0].read_text(encoding="utf-8").replace(
        "agentlang 0.2;", "agentlang 0.1;", 1
    )
    if not rejects_lark(parser, v01_domain_mutation):
        raise AssertionError("v0.1 grammar accepted a v0.2 domain clause")
    with tempfile.TemporaryDirectory(prefix="agentlang-grammar-version-") as directory:
        path = Path(directory) / "domain-in-v01.al"
        path.write_text(v01_domain_mutation, encoding="utf-8")
        if cli_accepts(options.al, path):
            raise AssertionError("executable parser accepted a v0.2 domain clause in v0.1")

    reference = baseline[0].read_text(encoding="utf-8")
    mutations = {
        "missing return semicolon": reference[: reference.rfind(";")] + reference[reference.rfind(";") + 1 :],
        "missing module semicolon": reference.replace("module alerts;", "module alerts", 1),
        "empty record": reference.replace("module alerts;", "module alerts;\nrecord Empty {}", 1),
        "unterminated function": reference.rsplit("}", 1)[0],
    }
    with tempfile.TemporaryDirectory(prefix="agentlang-grammar-") as directory:
        path = Path(directory) / "mutation.al"
        for label, source in mutations.items():
            lark_rejected = rejects_lark(parser, source)
            path.write_text(source, encoding="utf-8")
            cli_rejected = not cli_accepts(options.al, path)
            if not lark_rejected or not cli_rejected:
                raise AssertionError(
                    f"{label}: expected both parsers to reject; "
                    f"Lark rejected={lark_rejected}, executable rejected={cli_rejected}"
                )
    print(
        f"grammar parity: {len(baseline)} v0.1 baseline modules + {len(split_sources)} split modules + "
        f"{len(v02_examples)} v0.2 module accepted; {len(mutations)} negative mutations rejected by both; "
        "v0.1 rejects the v0.2 domain clause"
    )
    return 0


def check_cli(al: Path, target: Path, accepted: bool) -> None:
    actual = cli_accepts(al, target)
    if actual != accepted:
        raise AssertionError(f"{target}: executable parser acceptance was {actual}, expected {accepted}")


def cli_accepts(al: Path, target: Path) -> bool:
    result = subprocess.run([str(al), "check", str(target)], capture_output=True, text=True)
    return result.returncode == 0


def rejects_lark(parser: Lark, source: str) -> bool:
    try:
        parser.parse(source)
    except UnexpectedInput:
        return True
    return False


if __name__ == "__main__":
    raise SystemExit(main())
