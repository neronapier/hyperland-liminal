// Botones de copiar. Sin JavaScript el comando sigue visible y seleccionable.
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
    estado.textContent = ok ? 'Comando copiado' : 'No se pudo copiar. El comando está seleccionado: pulsa Ctrl+C.';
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
