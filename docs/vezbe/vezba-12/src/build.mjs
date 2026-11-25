// Gradi četiri PDF-a Vežbe 12: node src/build.mjs
import path from 'path';
import { fileURLToPath } from 'url';
import { build } from '../../common/build.mjs';

await build({ number: 12, title: 'OpenFlow controller i Flowdeck (uvod)', root: path.join(path.dirname(fileURLToPath(import.meta.url)), '..') });
