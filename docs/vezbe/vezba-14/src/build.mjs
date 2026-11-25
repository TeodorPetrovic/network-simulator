// Gradi četiri PDF-a Vežbe 14: node src/build.mjs
import path from 'path';
import { fileURLToPath } from 'url';
import { build } from '../../common/build.mjs';

await build({ number: 14, title: 'Network slicing LAN-a u Flowdeck-u', root: path.join(path.dirname(fileURLToPath(import.meta.url)), '..') });
