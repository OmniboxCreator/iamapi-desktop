"""Check that the user documentation in docs/guide matches the code, in English and French.

In a page, a comment such as <!-- names: operators --> marks the table that follows as the full
list of these names. They are compared with the code both ways. Bold text is kept for labels of
the application. Needs Node, like the documentation itself: script functions are listed by running
the prelude that defines them.
"""
import json
import re
import subprocess
import sys
from pathlib import Path

root = Path(__file__).resolve().parents[1]
guide = root / "docs/guide"
problems = []


def read(name):
    return (root / name).read_text(encoding="utf-8")


def between(text, start, end):
    """Text after `start` and before the next `end`. A moved piece of code must not pass for an empty list."""
    _, found, rest = text.partition(start)
    if not found or end not in rest:
        sys.exit(f"scripts/docs.py no longer finds {start!r} in the code. Update it.")
    return rest.partition(end)[0]


def catalog(language):
    def flat(value, prefix=""):
        for key, one in value.items():
            if isinstance(one, dict):
                yield from flat(one, f"{prefix}{key}.")
            else:
                yield prefix + key, one

    return dict(flat(json.loads(read(f"locales/{language}.json"))))


# Appended to the prelude: nothing leaves its module but these names.
LIST_FUNCTIONS = r"""
const show = process.stdout.write.bind(process.stdout);
const request = {
  name: 'r', method: 'GET', url: 'http://a.test/', headers: [], path_params: [], tags: [], execution_mode: 'standalone',
};
const response = { status: 200, reason: 'OK', headers: [], body: '', duration: 1, url: 'http://a.test/', head_size: 0, body_size: 0 };
const input = JSON.stringify({ request, response, body: 'null', collection: 'c' });
install(new Proxy({}, { get: (_, name) => (name === 'input' ? () => input : () => undefined) }));
const NESTED = ['cookies', 'runner', 'iterationData', 'headerList'];
const names = (value, path) => Object.keys(value).flatMap((key) =>
  NESTED.includes(key) ? names(value[key], `${path}.${key}`) : [`${path}.${key}`]);
const jar = names(bru.cookies.jar(), 'bru.cookies.jar()');
show(JSON.stringify({
  bru: [...names(bru, 'bru'), ...jar], req: names(req, 'req'), res: ['res', ...names(res, 'res')],
  absent: Object.entries(ABSENT).flatMap(([on, all]) => all.map((name) => (on === 'global' ? name : `${on}.${name}`))),
}));
"""


def script_functions():
    prelude = between(read("core/src/script/child/library.rs"), "const PRELUDE", ");")
    files = re.findall(r'include_str!\("\.\./js/([\w./-]+)"\)', prelude)
    source = "".join(read(f"core/src/script/js/{name}") for name in files) + LIST_FUNCTIONS
    try:
        done = subprocess.run(["node", "--input-type=module", "-"], input=source, capture_output=True, encoding="utf-8")
    except FileNotFoundError:
        sys.exit("scripts/docs.py needs Node to list the script functions.")
    if done.returncode:
        sys.exit(f"The script prelude no longer runs in Node. Update scripts/docs.py.\n{done.stderr}")
    return json.loads(done.stdout)


def libraries():
    embedded = between(read("core/src/script/child/library.rs"), "const SOURCES", "\n];")
    own = between(read("core/src/script/js/prelude.js"), "const own = {", "\n  };")
    return re.findall(r'\(\s*"([\w-]+)",\s*\w+!', embedded) + re.findall(r"^    '?([\w-]+)'?: \(\) =>", own, re.M)


def words(text):
    """Names on the left of the arms of a Rust match."""
    arms = re.findall(r'^\s*\(?((?:"\w+"(?:\s*\|\s*)?)+)[^"\n]*?(?:=>|,)', text, re.M)
    return [word for arm in arms for word in re.findall(r'"(\w+)"', arm)]


def postman():
    """Calls of `pm` and `postman` that the import translates, and the older variables."""
    rules, calls = (read(f"core/src/convert/postman/scripts/{name}.rs") for name in ("rules", "calls"))
    body = {name: between(rules, f"fn {name}(", "\n}\n") for name in
            ("rule", "request", "variable", "cookies", "address", "received_headers", "sent_headers", "status_check", "body_check")}
    lists = {name: re.findall(r'"(\w+)"', between(rules, f"const {name}: ", "];")) for name in ("LISTS", "QUERY")}
    body |= {name: between(calls, f"fn {name}(", "\n    }\n") for name in ("pm", "contextual", "assign", "postman", "legacy", "assertion")}

    def methods(right):
        """Values of the `method` that this arm gives to another table."""
        used = [name for name in ("variable", "cookies", "address", "received_headers", "sent_headers") if f"{name}(" in right]
        found = [word for name in used for word in words(body[name])]
        lent = lists["LISTS"] if any("LISTS.contains" in body[name] for name in used) else []
        return found + lent + (lists["QUERY"] if "QUERY.contains" in right else [])

    names = set()
    for part in ("rule", "request", "pm", "contextual", "assign"):
        for left, right in re.findall(r'^\s*((?:\["[^\]]*\](?:\s*\|\s*)?)+)(.*?)(?=^\s*\["|\Z)', body[part], re.M | re.S):
            for pattern in re.findall(r"\[([^\]]*)\]", left):
                paths = ["pm"]
                for item in pattern.split(","):
                    item = item.strip()
                    known = re.findall(r'"(\w+)"', item) or (methods(right) if item == "method" else [])
                    paths = [f"{path}.{one}" for path in paths for one in known] if known else paths
                names.update(paths)
    # A group handled by another table, or an assertion, below.
    names -= {"pm.request", "pm.response", "pm.response.to", "pm.response.not", "pm.vault", "pm.visualizer"}
    checks = [*words(body["status_check"]), *words(body["body_check"]), *re.findall(r'key == "(\w+)"', body["assertion"]), "status"]
    older = re.findall(r'^\s*\("(\w+)", ', body["legacy"], re.M)
    return names, {f"postman.{name}" for name in words(body["postman"])}, set(checks), set(older)


def shortcuts(texts):
    table = between(read("app/src/lib/shortcuts.ts"), "const TABLE", "\n}")
    labels = {"Control": "Ctrl", "Enter": texts["ui.key.enter"], "Escape": texts["ui.key.escape"], "Shift": texts["ui.key.shift"]}
    combinations = [re.findall(r"'([^']+)'", keys) for keys in re.findall(r"keys: \[(.*?)\]", table)]
    return ["+".join(labels.get(key, key) for key in keys) for keys in combinations]


def names_of_code():
    arguments = read("cli/src/args.rs").partition("#[cfg(test)]")[0]
    kinds = between(read("core/src/model/auth.rs"), "pub enum Auth {", "\n    }")
    editable = between(read("app/src/screens/AuthPanel.svelte"), "const EDITABLE = ", "])\n")
    calls, former, checks, older = postman()
    return script_functions() | {
        "operators": re.findall(r"case '(\w+)':", between(read("core/src/run/assertions.js"), "switch (op) {", "default:")),
        "options": re.findall(r'"(--?[a-z][a-z-]*)"', arguments),
        "auth": re.findall(r'= "([\w-]+)"', kinds) + re.findall(r"'([a-z][\w-]+)'", editable.partition("? [] :")[2]),
        "generated": re.findall(r'"(\$\w+)"', between(read("core/src/vars/dynamic.rs"), "Some(match name {", "\n    })")),
        "libraries": libraries(),
        "postman": calls,
        "postman-former": former,
        "postman-checks": checks,
        "postman-older": older,
        "postman-libraries": re.findall(r'"([\w-]+)"', between(read("core/src/convert/postman/scripts/calls.rs"), "const LIBRARIES", "];")),
    }


def listed(text, topic):
    """Names in the first column of the tables marked for this topic. `.set` follows on from the name before it."""
    found = []
    for after in text.split(f"<!-- names: {topic} -->")[1:]:
        for row in after.lstrip().partition("\n\n")[0].splitlines()[2:]:
            found.extend(names_in(re.split(r"(?<!\\)\|", row)[1], topic))
    return found


def names_in(cell, topic):
    if topic == "shortcuts":
        return ["+".join(re.findall(r"<kbd>(.*?)</kbd>", cell))]
    found, before = [], ""
    for code in re.findall(r"`([^`]+)`", cell):
        # Arguments are for the reader, but `jar().clear` is not `jar`.
        name = re.sub(r"\((?!\)\.).*|[ =\[].*", "", code.removeprefix("await ").strip("{}"))
        before = name = before.rpartition(".")[0] + name if name.startswith(".") else name
        if topic == "postman-checks":
            name = name.rpartition(".")[2]
        found.append(name.partition(".")[0] if topic == "postman-older" else name)
    return found


def prose(text):
    """Without front matter, code or comments."""
    text = re.sub(r"\A---\n.*?\n---\n", "", text, flags=re.S)
    return re.sub(r"^```.*?^```$|<!--.*?-->|`[^`\n]+`", " ", text, flags=re.M | re.S)


def labels(texts):
    spaces = re.compile(r"[\s\u00a0\u202f]+")

    def same(text):
        return spaces.sub(" ", text).strip(" …↗:").replace("...", "…")

    known = [same(text) for key, text in texts.items() if key.startswith("ui.")]
    exact = set(known)
    # A label such as `Switch to {name}` is shown with a real name.
    open_ends = [re.sub(r"\\\{\w+\\\}", ".+", re.escape(text)) for text in known if re.search(r"\{\w+\}", text) and len(text) > 12]
    pattern = re.compile("|".join(open_ends))
    return lambda label: same(label) in exact or bool(pattern.fullmatch(same(label)))


def shape(text):
    """What both languages must share: headings, examples and checked lists."""
    return re.findall(r"^(#+) |^(<<< .+)|^(<!-- names: \S+ -->)", text, re.M)


def check_page(name, text, is_label):
    for block in re.findall(r"^```(js|yaml|json)\b", text, re.M):
        problems.append(f"{name}: put this {block} example in docs/guide/examples, where it is run, and include it with <<<")
    for example in re.findall(r"^<<< @/([^#{\[\n]+)", text, re.M):
        if not (guide / example.strip()).is_file():
            problems.append(f"{name}: {example} does not exist")
    if "{{" in prose(text):
        problems.append(f"{name}: write {{{{…}}}} as code, or the page loses it")
    for found in re.findall(r"(?<![\d.])\d+\.\d+\.\d+(?![\d.])", text):
        problems.append(f"{name}: no version number in a page, found {found}")
    for label in re.findall(r"\*\*(.+?)\*\*", prose(text)):
        for part in label.split(" → "):
            if not is_label(part):
                problems.append(f"{name}: {part!r} is not a label of the application")


def check_version():
    written = (guide / "version").read_text(encoding="utf-8").strip()
    current = subprocess.check_output([sys.executable, "scripts/version.py"], cwd=root, encoding="utf-8").strip()
    if written != current:
        problems.append(f"docs/guide describes {written}, the code is {current}. Review the pages, then change docs/guide/version")


def main():
    check_version()
    names = names_of_code()
    empty = [topic for topic, found in names.items() if not found]
    if empty:
        sys.exit(f"scripts/docs.py finds no name for {', '.join(empty)}. Update it.")
    skipped = ("node_modules", ".vitepress", "examples")
    every = {path.relative_to(guide).as_posix(): path for path in guide.rglob("*.md") if not path.relative_to(guide).parts[0] in skipped}
    english = {name for name in every if not name.startswith("fr/")}
    french = {name.removeprefix("fr/") for name in every if name.startswith("fr/")}
    problems.extend(f"{name}: missing in French" for name in sorted(english - french))
    problems.extend(f"fr/{name}: missing in English" for name in sorted(french - english))
    menu = set(re.findall(r"'([a-z]+/[\w-]+)'", between(read("docs/guide/.vitepress/config.mjs"), "const menu = [", "\n]")))
    problems.extend(f"{name}: not in the menu of config.mjs" for name in sorted(english - {"index.md"} - {f"{one}.md" for one in menu}))
    problems.extend(f"{one}: in the menu, but there is no such page" for one in sorted(menu - {name[:-3] for name in english}))
    texts = {name: path.read_text(encoding="utf-8") for name, path in every.items()}
    for path in sorted((guide / "examples").rglob("*.*")):
        example = path.relative_to(guide).as_posix()
        if not any(f"<<< @/{example}\n" in text for text in texts.values()):
            problems.append(f"{example}: no page shows this example")
    for name in sorted(english & french):
        if shape(texts[name]) != shape(texts[f"fr/{name}"]):
            problems.append(f"{name}: headings, examples or lists differ between the two languages")
    for language, prefix in (("en", ""), ("fr", "fr/")):
        own = {name: text for name, text in texts.items() if name.startswith("fr/") == bool(prefix)}
        words_of_application = catalog(language)
        is_label = labels(words_of_application)
        for name, text in own.items():
            check_page(name, text, is_label)
        for topic, expected in (names | {"shortcuts": shortcuts(words_of_application)}).items():
            where = [name for name, text in own.items() if f"<!-- names: {topic} -->" in text]
            if len(where) != 1:
                problems.append(f"{language}: exactly one page must list the {topic}, found {len(where)}")
                continue
            found = listed(own[where[0]], topic)
            problems.extend(f"{where[0]}: {one} ({topic}) is not described" for one in sorted(set(expected) - set(found)))
            problems.extend(f"{where[0]}: {one} ({topic}) is not in the code" for one in sorted(set(found) - set(expected)))
    if problems:
        sys.exit("\n".join(problems))
    print(f"{len(english)} pages in each language, {sum(len(set(found)) for found in names.values())} names checked")


if __name__ == "__main__":
    # The Windows console may not have every character of a page.
    sys.stderr.reconfigure(errors="backslashreplace")
    main()
