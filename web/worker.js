// Runs programs off the main thread, so that a slow one never freezes the page: the page just
// replaces this worker. The page also compiles the WebAssembly, once, and hands it over.
self.onmessage = async ({ data }) => {
  if (data.module) {
    if (data.glue) importScripts(data.glue);
    self.ready = wasm_bindgen({ module_or_path: data.module });
    await self.ready;
    self.postMessage({ prelude: wasm_bindgen.prelude() });
    return;
  }
  await self.ready;
  const started = performance.now();
  try {
    const result = JSON.parse(wasm_bindgen.run(JSON.stringify(data.request)));
    self.postMessage({ id: data.id, result, ms: performance.now() - started });
  } catch (e) {
    // The interpreter crashed, and can't be used again.
    self.postMessage({ id: data.id, crash: e.message });
  }
};
