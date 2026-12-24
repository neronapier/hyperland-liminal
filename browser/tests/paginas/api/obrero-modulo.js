export const dos = 2; postMessage('modulo ' + (await import('./modulo.js')).dos(3) + ' ' + import.meta.url.split('/').pop());
