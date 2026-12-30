"""Catch filesystem values passed directly to GUI text in Rust source."""

from pathlib import Path
import re
import sys

from tree_sitter import Language, Parser
import tree_sitter_rust


ROOT = Path(__file__).resolve().parents[1] / "ui" / "src"
RUST = Parser(Language(tree_sitter_rust.language()))
PATH = re.compile(r"(?:\w+_)?(?:path|file|folder|directory|directories|dir|media_dirs)")
CAPTURE = re.compile(r"\{(\w+)(?:[:}])")
TEXT = {
    "label", "weak", "strong", "small", "heading", "monospace", "colored_label",
    "selectable_label", "selectable_value", "button", "small_button", "link",
    "on_hover_text", "on_disabled_hover_text", "hint_text", "selected_text",
    "text_edit_singleline", "text_edit_multiline", "singleline", "multiline",
    "text", "title", "set_title", "post", "hint", "with_title", "simple_singleline",
}
CONSTRUCTORS = {"Label", "RichText", "Button", "Control", "Window", "CollapsingHeader"}
MESSAGES = {"notice", "note", "message", "hint", "tooltip", "label", "title"}


def spelling(node):
    return node.text.decode("utf-8")


def field(node, name):
    return node.child_by_field_name(name)


def name_of(node):
    if node.type == "field_expression":
        return spelling(field(node, "field"))
    return spelling(node).split("::")[-1]


def path_key(key):
    return key.type == "string_literal" and (
        bool(PATH.fullmatch(spelling(key).strip('"'))) or spelling(key) == '"project"'
    )


def raw(node, bindings):
    """Follow values through borrows, simple aliases and string conversions."""
    if node.type == "identifier":
        name = spelling(node)
        return bindings.get(name, bool(PATH.fullmatch(name)))
    if node.type == "field_expression":
        name = name_of(node)
        return bool(PATH.fullmatch(name)) or (
            name == "project" and spelling(field(node, "value")) in {"row", "session"}
        )
    if node.type == "index_expression":
        key = node.named_children[-1]
        if key.type == "string_literal":
            return path_key(key) or (
                spelling(key) == '"source"' and spelling(node.named_children[0]) == "file"
            )
        return raw(node.named_children[0], bindings)
    if node.type == "macro_invocation":
        return bad_format(node, bindings)
    if node.type == "if_expression":
        return any(raw(branch, bindings) for branch in node.named_children[1:])
    if node.type in {"block", "else_clause"} and node.named_children:
        return raw(node.named_children[-1], bindings)
    if node.type == "call_expression":
        func = field(node, "function")
        name = name_of(func)
        if name == "display_path" or spelling(func).endswith("UiPath::new"):
            return False
        args = field(node, "arguments").named_children
        # Path::display has no arguments. UI controls also have display(ctx, ...).
        if name in {"raw", "project_path"} or (name == "display" and not args):
            return True
        if name == "get" and any(path_key(arg) for arg in args):
            return True
        if name == "to_string_lossy":
            return ".file_name()" not in spelling(func)
        if name in {"file_name", "file_stem", "rsplit", "len", "is_empty", "is_some"}:
            return False
        return (
            func.type == "field_expression" and raw(field(func, "value"), bindings)
        ) or any(raw(arg, bindings) for arg in args)
    if node.type in {"reference_expression", "parenthesized_expression", "try_expression",
                     "await_expression", "assignment_expression", "type_cast_expression"}:
        return raw(node.named_children[-1], bindings)
    return False


def bad_format(node, bindings):
    # Macro arguments are token trees. Parse the same tokens as call arguments
    # so a safe argument never exempts a second, unformatted path.
    macro = name_of(field(node, "macro"))
    if macro not in {"format", "format_args", "write", "writeln"}:
        return False
    tokens = node.named_children[-1].text[1:-1]
    tree = RUST.parse(b"fn check(){show(" + tokens + b");}")
    block = field(tree.root_node.named_children[0], "body")
    call = block.named_children[0].named_children[0]
    args = [
        arg for arg in field(call, "arguments").named_children
        if arg.type not in {"line_comment", "block_comment"}
    ]
    if macro in {"write", "writeln"}:
        args = args[1:]
    if not args:
        return False
    local = bindings.copy()
    for arg in args[1:]:
        if raw(arg, bindings):
            return True
        if arg.type == "assignment_expression":
            local[spelling(field(arg, "left"))] = False
    literal = spelling(args[0]).replace("{{", "")
    return any(local.get(name, bool(PATH.fullmatch(name))) for name in CAPTURE.findall(literal))


def violations(source):
    """Return lines containing unformatted GUI text, excluding test-only items."""
    errors = []

    def visit(node, bindings):
        if node.type in {"function_item", "mod_item", "impl_item"}:
            prev = node.prev_named_sibling
            while prev and prev.type == "attribute_item":
                if spelling(prev).replace(" ", "") in {"#[test]", "#[cfg(test)]"}:
                    return
                prev = prev.prev_named_sibling
        if node.type in {"block", "function_item", "closure_expression"}:
            bindings = bindings.copy()
        bad = False
        if node.type == "macro_invocation":
            bad = bad_format(node, bindings)
        elif node.type == "call_expression":
            func = field(node, "function")
            name = name_of(func)
            constructor = name == "new" and (
                spelling(func).rpartition("::")[0].split("::")[-1] in CONSTRUCTORS
            )
            append = name == "push_str" and func.type == "field_expression" and (
                name_of(field(func, "value")) in MESSAGES
            )
            if name in TEXT or constructor or append:
                args = field(node, "arguments").named_children
                if name in {"selectable_label", "selectable_value", "colored_label"}:
                    args = args[-1:]
                bad = any(raw(arg, bindings) for arg in args)
        elif node.type in {"let_declaration", "assignment_expression"}:
            declaration = node.type == "let_declaration"
            target = field(node, "pattern" if declaration else "left")
            value = field(node, "value" if declaration else "right")
            if value and target.type in {"identifier", "field_expression"}:
                name = name_of(target)
                unsafe = raw(value, bindings)
                bad = name in MESSAGES and unsafe
                if target.type == "identifier":
                    bindings[name] = unsafe
        if bad:
            errors.append(node.start_point.row + 1)
        for child in node.named_children:
            visit(child, bindings)

    visit(RUST.parse(source.encode()).root_node, {})
    return sorted(set(errors))


def main():
    count = 0
    for path in sorted(ROOT.rglob("*.rs")):
        if (path == ROOT / "widgets/path.rs" or "tests" in path.relative_to(ROOT).parts
                or path.stem == "tests" or path.stem.endswith("_tests")):
            continue
        for line in violations(path.read_text(encoding="utf-8")):
            print(f"{path.relative_to(ROOT.parent.parent)}:{line}: "
                  "use UiPath, display_path or a path field for GUI text", file=sys.stderr)
            count += 1
    print(f"GUI path violations: {count}")
    return int(count > 0)


if __name__ == "__main__":
    sys.exit(main())
