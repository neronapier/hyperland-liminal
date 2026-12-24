// `t(name, code, expected)`: `print` only when something is not as expected. The last line says how many there were.
let count = 0;
const show = x => typeof x === 'string' ? JSON.stringify(x)
  : Array.isArray(x) ? '[' + x.map(show).join() + ']'
  : typeof x === 'object' && x ? JSON.stringify(x)
  : Object.is(x, -0) ? '-0' : String(x);
function eq(got, wanted, name) {
  count++;
  if (show(got) !== show(wanted)) print(`BAD ${name}: ${show(got)} instead of ${show(wanted)}`);
}
function t(name, code, wanted) {
  try { eq(code(), wanted, name); } catch (e) { count++; print(`BAD ${name}: ${e}\n${e && e.stack}`); }
}
