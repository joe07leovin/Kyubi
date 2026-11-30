// FUXA's read script for each reading tag (its scaleReadFunction): `value` is the whole message as
// it arrived, `path` the field the output's signed map names for the tag (`readable.value`). The
// field's value is returned, one JSON level per dot; a message without it is no value.
let at;
try {
    at = typeof value === 'string' ? JSON.parse(value) : value;
} catch (notJson) {
    return null;
}
for (const key of String(path).split('.')) {
    if (at === null || typeof at !== 'object' || !Object.prototype.hasOwnProperty.call(at, key)) {
        return null;
    }
    at = at[key];
}
return at === undefined ? null : at;
