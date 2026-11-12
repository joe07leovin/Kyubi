"""Current collector config shared by disposable demos and package rehearsals."""
import json
from pathlib import Path


def value(item):
    """Encode the small TOML value subset used by the package contract."""
    if isinstance(item, str):
        return json.dumps(item)
    if isinstance(item, bool):
        return str(item).lower()
    if isinstance(item, dict):
        return "{ " + ", ".join(json.dumps(key) + " = " + value(val) for key, val in item.items()) + " }"
    if isinstance(item, list):
        return "[" + ", ".join(map(value, item)) + "]"
    return str(item)


def document(identity, state, log=None, *, schema=(), naming=(), defaults=None, ontology=None):
    """Explicit selections only: an empty selection never invents context."""
    quote = json.dumps
    edge = f'[edge]\nid = {quote(identity)}\nstate_dir = {quote(str(Path(state).resolve()))}\nlog_dir = {quote(str(Path(log or Path(state) / "raw").resolve()))}\n'
    if ontology:
        edge += f'ontology = {quote(str(Path(ontology).resolve()))}\n'
    edge += '\n[context]\npacks = ' + quote(list(schema)) + '\n'
    if schema:
        edge += 'directory = ' + quote(str(Path(__file__).resolve().parents[1] / 'context/schema')) + '\n'
    if defaults:
        edge += '[context.defaults]\n' + ''.join(quote(k) + ' = ' + quote(v) + '\n' for k, v in defaults.items())
    edge += '\n[naming]\npacks = ' + quote(list(naming)) + '\n'
    if naming:
        edge += 'directory = ' + quote(str(Path(__file__).resolve().parents[1] / 'context/naming')) + '\n'
    return edge
