import { build, preview } from "vite";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("../", import.meta.url));
const clients = new Set();
const reloadPlugin = {
  name: "cloudroom-build-reload",
  transformIndexHtml() {
    return [{
      tag: "script",
      children: 'new EventSource("/__cloudroom_reload").addEventListener("build", () => location.reload());',
      injectTo: "head",
    }];
  },
  configurePreviewServer(server) {
    server.middlewares.use("/__cloudroom_reload", (_request, response) => {
      response.writeHead(200, {
        "Content-Type": "text/event-stream",
        "Cache-Control": "no-cache",
        "Connection": "keep-alive",
      });
      response.write(": connected\n\n");
      clients.add(response);
      response.on("close", () => clients.delete(response));
    });
  },
};

const watcher = await build({ root, plugins: [reloadPlugin], build: { watch: {}, emptyOutDir: false } });
try {
  await new Promise((resolve, reject) => {
    const ready = event => {
      if (event.code === "END") { watcher.off("event", ready); resolve(); }
      else if (event.code === "ERROR") { watcher.off("event", ready); reject(event.error); }
    };
    watcher.on("event", ready);
  });
} catch (error) {
  await watcher.close();
  throw error;
}

// Only listen after the first bundle is complete, so Tauri's readiness check
// cannot open a WebView against incomplete output. Reload only after later builds.
const server = await preview({ root, plugins: [reloadPlugin], preview: { host: "127.0.0.1", port: 1420, strictPort: true } });
server.printUrls();
watcher.on("event", event => {
  if (event.code === "END") for (const client of clients) client.write("event: build\ndata: ready\n\n");
});

let closing = false;
async function close() {
  if (closing) return;
  closing = true;
  for (const client of clients) client.end();
  await server.close();
  await watcher.close();
}
process.once("SIGINT", () => { void close(); });
process.once("SIGTERM", () => { void close(); });
