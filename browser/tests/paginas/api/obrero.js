importScripts('sumar.js');
onmessage = e => { if (e.data === 'falla') nada.de.nada; else atiende(e); };
async function atiende(e) {
  if (e.data === 'cierra') { postMessage('adios'); close(); return; }
  if (e.data === 'quien') {
    const r = await fetch('datos.json');
    postMessage({nombre: name, datos: await r.json(), ventana: typeof window, documento: typeof document, caja: typeof localStorage, propio: self === globalThis, clase: self instanceof WorkerGlobalScope && String(self), donde: location.pathname.split('/').pop()});
    return;
  }
  postMessage({suma: sumar(e.data.n), mapa: e.data.mapa.get('a'), fecha: e.data.fecha.getTime(), mismo: e.data.yo === e.data, vista: e.data.vista}, [e.data.vista.buffer]);
}
