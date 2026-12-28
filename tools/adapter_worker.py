"""Version 1 offline mappings. Interpret a closed set of expressions, never Python bytecode."""

import ast
import json
import operator
import sys

ARITHMETIC = {ast.Add: operator.add, ast.Sub: operator.sub, ast.Mult: operator.mul,
              ast.FloorDiv: operator.floordiv, ast.Mod: operator.mod}


def check(condition):
    if not condition:
        raise ValueError("Unsupported offline mapping")


def expression(node, names):
    if isinstance(node, ast.Constant):
        value = node.value
        check(value is None or type(value) is str and len(value) <= 96
              or type(value) is int and 0 <= value <= 65535)
        return lambda env: value
    if isinstance(node, ast.Name) and node.id in names:
        return lambda env: env[node.id]
    if isinstance(node, ast.IfExp):
        test = expression(node.test, names)
        yes = expression(node.body, names)
        no = expression(node.orelse, names)
        return lambda env: yes(env) if test(env) else no(env)
    if isinstance(node, ast.Compare) and len(node.ops) == 1 and isinstance(node.ops[0], ast.Eq):
        left = expression(node.left, names)
        right = expression(node.comparators[0], names)
        return lambda env: left(env) == right(env)
    if isinstance(node, ast.BinOp) and type(node.op) in ARITHMETIC:
        op = ARITHMETIC[type(node.op)]
        left = expression(node.left, names)
        right = expression(node.right, names)

        def calculate(env):
            a, b = left(env), right(env)
            check(type(a) is int and type(b) is int)
            result = op(a, b)
            check(abs(result) <= 2**31 - 1)
            return result

        return calculate
    raise ValueError("Unsupported expression")


def functions(source):
    tree = ast.parse(source.removeprefix("\ufeff"))
    check(sum(1 for _ in ast.walk(tree)) <= 512)
    signatures = {"route": ["key", "operation"], "map_cc": ["key", "value"]}
    result = {}
    for node in tree.body:
        check(isinstance(node, ast.FunctionDef) and node.name in signatures
              and node.name not in result and not node.decorator_list and not node.returns
              and not getattr(node, "type_params", []))
        args = node.args
        names = signatures[node.name]
        check(not (args.posonlyargs or args.kwonlyargs or args.defaults or args.vararg or args.kwarg)
              and [a.arg for a in args.args if not a.annotation] == names and len(args.args) == 2)
        check(len(node.body) == 1 and isinstance(node.body[0], ast.Return))
        result[node.name] = expression(node.body[0].value, names)
    check("route" in result)
    return result


def execute(request):
    program = functions(request["script"])
    routes = []
    ids = request["providers"]
    for key in ids:
        row = {"key": key}
        for operation in ("read", "write"):
            target = program["route"]({"key": key, "operation": operation})
            check(target is None or type(target) is str and target in ids)
            row[operation] = target
        if row["read"] is None:
            check(row["write"] is None)
            continue
        if ids[row["read"]] == "midi_cc":
            table = [program["map_cc"]({"key": key, "value": i}) for i in range(128)]
            check(all(type(n) is int for n in table) and sorted(table) == list(range(128)))
            row["cc"] = table
        routes.append(row)
    check(routes)
    return routes


if __name__ == "__main__":
    request = json.loads(sys.stdin.buffer.read().decode("utf-8"))
    print(json.dumps(execute(request), separators=(",", ":")))
