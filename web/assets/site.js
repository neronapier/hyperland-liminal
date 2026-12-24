import iso from './descarga.js';

// Descarga: enseña los datos de descarga.js o dice que aún no hay imagen.
const datos = {
  version: iso.version,
  url: /^https:\/\/\S+\.iso$/.test(iso.url) ? iso.url : '',
  tamano: iso.bytes > 0 ? `${(iso.bytes / 1e9).toLocaleString('es', { maximumFractionDigits: 1 })} GB` : '',
  sha256: /^[0-9a-f]{64}$/i.test(iso.sha256) ? iso.sha256.toLowerCase() : '',
  // En grupos de cuatro, como la escribe gpg.
  clave: /^[0-9A-F]{40}$/i.test(iso.clave) ? iso.clave.toUpperCase().match(/.{4}/g).join(' ') : '',
};
const estadoIso = Object.values(datos).every(Boolean) ? 'lista' : 'pendiente';
document.querySelectorAll('[data-descarga]').forEach((e) => { e.hidden = e.dataset.descarga !== estadoIso; });
if (estadoIso === 'lista') {
  document.querySelectorAll('[data-iso]').forEach((e) => {
    if (e.dataset.iso === 'url') e.href = datos.url;
    else if (e.dataset.iso === 'firma') e.href = `${datos.url}.sig`;
    else if (e.dataset.iso === 'publica') e.href = new URL('liminal.gpg', datos.url).href;
    else e.textContent = datos[e.dataset.iso];
  });
}

// Botones de copiar. Sin JavaScript el texto sigue visible y seleccionable.
const estado = document.getElementById('estado');

async function copiar(texto) {
  if (navigator.clipboard && window.isSecureContext) {
    try { await navigator.clipboard.writeText(texto); return true; } catch { /* sigue con el método antiguo */ }
  }
  const t = document.createElement('textarea');
  t.value = texto;
  t.readOnly = true;
  t.style.cssText = 'position:fixed;top:0;opacity:0';
  document.body.append(t);
  t.select();
  const ok = document.execCommand('copy');
  t.remove();
  return ok;
}

document.querySelectorAll('[data-copy]').forEach((boton) => {
  const code = boton.parentElement.querySelector('code');
  const etiqueta = boton.querySelector('span');
  const original = etiqueta.textContent;
  let reloj;
  boton.hidden = false;
  boton.addEventListener('click', async () => {
    const ok = await copiar(code.textContent.trim());
    boton.focus({ preventScroll: true });
    if (!ok) getSelection().selectAllChildren(code);
    etiqueta.textContent = ok ? 'Copiado' : 'Pulsa Ctrl+C';
    estado.textContent = ok ? 'Copiado al portapapeles' : 'No se pudo copiar. El texto está seleccionado: pulsa Ctrl+C.';
    clearTimeout(reloj);
    reloj = setTimeout(() => { etiqueta.textContent = original; estado.textContent = ''; }, 2200);
  });
});

// Índice de la guía: marca el apartado que se está leyendo.
const enlaces = new Map([...document.querySelectorAll('.toc a')].map((a) => [a.hash.slice(1), a]));
if (enlaces.size) {
  const partes = [...document.querySelectorAll('.art section')];
  const marcar = () => {
    let actual = partes[0];
    for (const p of partes) if (p.getBoundingClientRect().top < innerHeight * 0.35) actual = p;
    if (innerHeight + scrollY >= document.documentElement.scrollHeight - 4) actual = partes.at(-1);
    enlaces.forEach((a, id) => id === actual.id ? a.setAttribute('aria-current', 'true') : a.removeAttribute('aria-current'));
  };
  addEventListener('scroll', marcar, { passive: true });
  marcar();
}
