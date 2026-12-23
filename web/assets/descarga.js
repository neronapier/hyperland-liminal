// Único sitio donde se configura la descarga de Liminal OS.
// Para publicar una imagen, rellena los cuatro valores. Si falta alguno o está mal escrito,
// la web dice que todavía no hay imagen publicada y no enseña ningún enlace.
export default {
  version: '',  // la del nombre del archivo: '2026.12.23'
  url: '',      // dirección completa del .iso, con https://
  bytes: 0,     // tamaño exacto: stat -c %s liminal-os-….iso
  sha256: '',   // los 64 caracteres del archivo .iso.sha256
};
