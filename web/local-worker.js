// The same Rust decoder runs on desktop and in this worker. The UI thread never
// reads a dat container into memory or waits for a synchronous disk operation.
import init, { web_sq_open, web_sq_read, web_creator, web_creator_benchmark } from './pkg/xivsim.js';

let files, benchmark;
const reader = new FileReaderSync();
// Each installation has its own indexes and .dat offsets. Never merge
// identically named chunks from the game and benchmark into one map.
const archive = path => path.startsWith('benchmark/')
  ? benchmark?.get(path.slice('benchmark/'.length)) : files.get(path);
globalThis.xivHasFile = path => Boolean(archive(path));
globalThis.xivReadFile = (path, offset, length) => {
  const file = archive(path);
  if (!file || (!length && !/\.index2?$/.test(path))) throw Error('Missing SqPack file: ' + path);
  const bytes = length ? file.slice(offset, offset + length) : file;
  return new Uint8Array(reader.readAsArrayBuffer(bytes));
};

self.onmessage = async ({ data: { id, op, arg } }) => {
  try {
    let value;
    switch (op) {
      case 'open':
        files = arg.files;
        await init({ module_or_path: arg.module });
        web_sq_open();
        // The benchmark can contain only the assets it overrides. Only the base
        // installation is expected to provide the full Excel index.
        if (!arg.benchmark && !web_sq_read('exd/root.exl')?.length) throw Error('Missing exd/root.exl');
        benchmark = arg.overlay;
        if (benchmark) web_creator_benchmark(true);
        value = true;
        break;
      case 'benchmark':
        benchmark = arg;
        web_creator_benchmark(Boolean(benchmark));
        value = true;
        break;
      case 'read': value = web_sq_read(arg); break;
      case 'creator': value = JSON.parse(web_creator(JSON.stringify(arg))); break;
      default: throw Error('Unknown command');
    }
    self.postMessage({ id, value }, value instanceof Uint8Array ? [value.buffer] : []);
  } catch (e) {
    self.postMessage({ id, error: String(e) });
  }
};
