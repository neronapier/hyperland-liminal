# Seguridad

## Avisar de un fallo

Si has encontrado un fallo que alguien podría aprovechar, **no abras una incidencia pública**. Usa el aviso privado de GitHub, que solo ve quien mantiene el proyecto:

**[Avisar en privado](https://github.com/neronapier/hyperland-liminal/security/advisories/new)** (pestaña «Security», «Report a vulnerability»). Hace falta una cuenta de GitHub.

Si ese botón no aparece, abre una [incidencia](https://github.com/neronapier/hyperland-liminal/issues) que diga solo que quieres avisar de un fallo de seguridad, sin contar cuál es, y se abrirá un canal privado.

Ayuda mucho saber:

- qué se puede conseguir con el fallo, y desde dónde: una web, otro programa, otra cuenta del equipo, la red;
- los pasos para repetirlo;
- la versión: `pacman -Q liminal liminal-os liminal-browser`.

No incluyas contraseñas, claves de recuperación ni datos tuyos o de otras personas.

Este proyecto lo mantiene una persona en su tiempo libre: no hay un plazo garantizado ni recompensas. El arreglo se publica con una nota en el [CHANGELOG](CHANGELOG.md) y con tu nombre, si quieres.

## Qué entra aquí

- Lo de este repositorio: `liminal`, Umbra, el instalador, las recetas de `packages/` y Liminal Browser.
- Los fallos de Arch Linux, del núcleo, de Hyprland o de otros programas se avisan a su proyecto. Si es una receta o un parche nuestro lo que los causa, es de aquí.
- Liminal Browser está en pruebas y nadie de fuera lo ha revisado. Lo que protege y lo que no, en [browser/SEGURIDAD.md](browser/SEGURIDAD.md).

Solo la última versión recibe arreglos.

---

**In English.** Please report vulnerabilities privately through [GitHub's private reporting](https://github.com/neronapier/hyperland-liminal/security/advisories/new), not in a public issue. If that button is missing, open an issue saying only that you have a security report, with no details. Only the latest version gets fixes. English is fine.
