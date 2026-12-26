// The data of the page: one request for each file, or the packed data of an offline report.
'use strict';

(graph => {
  // `status` is the status of the answer. It is 0 when there is no answer.
  class LoadError extends Error {
    constructor(name, status) {
      super(`${name}: ${status || 'no answer'}`);
      this.status = status;
    }
  }

  // The offline report holds a gzip file as base64 text.
  async function unpack(element) {
    const packed = atob(element.textContent.trim());
    const bytes = Uint8Array.from({ length: packed.length }, (_, k) => packed.charCodeAt(k));
    const stream = new Blob([bytes]).stream().pipeThrough(new DecompressionStream('gzip'));
    return JSON.parse(await new Response(stream).text());
  }

  let report = null;

  async function fromReport(element, name) {
    report ||= unpack(element);
    const files = await report;
    if (!Object.hasOwn(files, name)) throw new LoadError(name, 404);
    return files[name];
  }

  // Read one file, for example `state.json` or `1/index.json`. The state names the folder of the
  // files of the steps. An offline report has no folder.
  async function load(name, folder = '') {
    const packed = document.getElementById('graph-data');
    if (packed) return fromReport(packed, name);
    const path = ['graph', folder, name].filter(Boolean).join('/');
    // The connection can end before the answer or inside it.
    const noAnswer = () => { throw new LoadError(name, 0); };
    const answer = await fetch(path, { cache: 'no-cache' }).catch(noAnswer);
    if (!answer.ok) throw new LoadError(name, answer.status);
    return answer.json().catch(noAnswer);
  }

  graph.data = { load, LoadError };
})(SemillaGraph);
