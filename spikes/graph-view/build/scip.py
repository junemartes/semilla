"""Read the occurrences of a SCIP index (protobuf) with no library."""
from pathlib import Path


def varint(buf, at):
    value = shift = 0
    while True:
        byte = buf[at]
        at += 1
        value |= (byte & 127) << shift
        if byte < 128:
            return value, at
        shift += 7


def fields(buf):
    at = 0
    while at < len(buf):
        key, at = varint(buf, at)
        wire = key & 7
        if wire == 2:
            size, at = varint(buf, at)
            yield key >> 3, buf[at:at + size]
            at += size
        elif wire == 0:
            value, at = varint(buf, at)
            yield key >> 3, value
        else:
            at += 8 if wire == 1 else 4


def signature(info):
    """(symbol, its text with the type) of a SymbolInformation message."""
    symbol = text = ""
    for n, v in fields(info):
        if n == 1:
            symbol = bytes(v).decode()
        elif n == 7:
            text = next((bytes(x).decode() for k, x in fields(v) if k == 5), "")
    return symbol, text


def names(path):
    """The occurrences, and the signature of each symbol. A local symbol has the key (file, symbol)."""
    signatures = {}
    return list(occurrences(path, signatures)), signatures


def occurrences(path, signatures):
    """Yield (file, line from 1, first byte, last byte, symbol, is definition)."""
    for number, document in fields(memoryview(Path(path).read_bytes())):
        if number != 2:
            continue
        parts = list(fields(document))
        name = next(bytes(v).decode() for k, v in parts if k == 1)
        for k, occurrence in parts:
            if k == 3:
                symbol, text = signature(occurrence)
                signatures[(name, symbol) if symbol.startswith("local ") else symbol] = text
            if k != 2:
                continue
            place, symbol, roles = [], "", 0
            for n, v in fields(occurrence):
                if n == 1:
                    at = 0
                    while at < len(v):
                        one, at = varint(v, at)
                        place.append(one)
                elif n == 2:
                    symbol = bytes(v).decode()
                elif n == 3:
                    roles = v
            if place:
                yield name, place[0] + 1, place[1], place[-1], symbol, bool(roles & 1)
