// Lo mínimo para probar: cada prueba dice si va bien por la consola, y la última línea, cuántas fueron.
let bien = 0, mal = 0;
const cola = [];
function prueba(nombre, f) { cola.push([nombre, f]); }
function igual(a, b, que = '') {
  const x = JSON.stringify(a), y = JSON.stringify(b);
  if (x !== y) throw new Error(`${que} salió ${x} y se esperaba ${y}`);
}
function lanza(nombre, f) {
  try { f(); } catch (e) { return igual(e.name, nombre); }
  throw new Error(`no lanzó ${nombre}`);
}
const espera = ms => new Promise(r => setTimeout(r, ms));
async function corre() {
  for (const [nombre, f] of cola) {
    try {
      await Promise.race([f(), espera(4000).then(() => { throw new Error('no terminó'); })]);
      bien++;
    } catch (e) {
      mal++;
      console.log(`FALLO ${nombre}: ${e && e.stack || e}`);
    }
  }
  console.log(`FIN ${bien} bien, ${mal} mal`);
}
addEventListener('load', corre);
// Ratón y teclado de verdad: quien lanza la prueba lee la línea, lo hace y avisa con una tecla que nadie usa.
// Cada orden: «mueve x y», «baja x y [veces]», «sube x y», «tecla Nombre [ctrl|shift|alt…]», «escribe texto», «pega texto».
const mano = (...ordenes) => new Promise(r => {
  addEventListener('keydown', function hecho(e) {
    if (e.key !== 'F20') return;
    e.stopImmediatePropagation();
    removeEventListener('keydown', hecho, true);
    r();
  }, true);
  console.log('MANO ' + ordenes.join('|'));
});
// El centro de un elemento, o el punto a esa parte de su ancho y su alto.
const punto = (e, x = .5, y = .5) => {
  const r = e.getBoundingClientRect();
  return `${r.x + r.width * x} ${r.y + r.height * y}`;
};
const pulsa = (e, x, y) => { const p = punto(e, x, y); return mano(`mueve ${p}`, `baja ${p}`, `sube ${p}`); };
