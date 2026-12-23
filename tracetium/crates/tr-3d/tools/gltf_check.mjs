// Black-box glTF check with the Khronos glTF-Validator (Apache-2.0, npm
// package "gltf-validator", not a build dependency). Usage:
//   NODE_PATH=<dir>/node_modules node tools/gltf_check.mjs a.glb b.glb …
// Prints one line per file; exit code 1 if any file has errors.
import { createRequire } from 'module';
import { readFileSync } from 'fs';
const require = createRequire(import.meta.url);
const validator = require(process.env.NODE_PATH ? process.env.NODE_PATH.split(':')[0] + '/gltf-validator' : 'gltf-validator');
let bad = 0;
for (const f of process.argv.slice(2)) {
  const r = await validator.validateBytes(new Uint8Array(readFileSync(f)), { uri: f, maxIssues: 50 });
  const i = r.issues;
  console.log(`${f}: errors=${i.numErrors} warnings=${i.numWarnings} infos=${i.numInfos} meshes=${r.info?.meshCount ?? '?'} tris=${r.info?.totalTriangleCount ?? '?'}`);
  for (const m of i.messages.filter(m => m.severity <= 1)) console.log(`  ${m.severity === 0 ? 'ERROR' : 'WARN'} ${m.code} ${m.pointer ?? ''} ${m.message}`);
  if (i.numErrors > 0) bad++;
}
process.exit(bad ? 1 : 0);
