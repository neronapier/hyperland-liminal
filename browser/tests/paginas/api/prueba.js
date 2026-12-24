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
