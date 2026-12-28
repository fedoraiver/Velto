def route(key, operation):
    return (None if key == "level_macro" else
            key if operation == "read" else
            "level_macro" if key == "level" else
            None if key == "program" else key)


def map_cc(key, value):
    return 127 - value if key == "expression" else value
