// Almacenamiento persistente de partidas (.sav) en IndexedDB.
// Cada ROM usa una clave única basada en su título, checksum y tamaño.

const DB_NAME = "rustboy-saves";
const DB_VERSION = 1;
const STORE_NAME = "sram";

/** Abre (o crea) la base de datos IndexedDB del emulador. */
function openDatabase() {
  return new Promise((resolve, reject) => {
    const request = indexedDB.open(DB_NAME, DB_VERSION);
    request.onupgradeneeded = () => {
      const db = request.result;
      if (!db.objectStoreNames.contains(STORE_NAME)) {
        db.createObjectStore(STORE_NAME);
      }
    };
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error);
  });
}

/** Lee los bytes de guardado (.sav) asociados a `key`, o devuelve `null` si no existen. */
export async function loadSaveFromDb(key) {
  if (!key) return null;
  const db = await openDatabase();
  return new Promise((resolve, reject) => {
    const tx = db.transaction(STORE_NAME, "readonly");
    const store = tx.objectStore(STORE_NAME);
    const req = store.get(key);
    req.onsuccess = () => {
      const value = req.result;
      resolve(value ? new Uint8Array(value) : null);
    };
    req.onerror = () => reject(req.error);
    tx.oncomplete = () => db.close();
  });
}

/** Guarda los bytes de RAM de batería (`Uint8Array`) en IndexedDB bajo `key`. */
export async function writeSaveToDb(key, data) {
  if (!key || !data) return;
  const db = await openDatabase();
  return new Promise((resolve, reject) => {
    const tx = db.transaction(STORE_NAME, "readwrite");
    const store = tx.objectStore(STORE_NAME);
    store.put(new Uint8Array(data), key);
    tx.oncomplete = () => {
      db.close();
      resolve();
    };
    tx.onerror = () => {
      db.close();
      reject(tx.error);
    };
  });
}
