// node upload.mjs NAME FOLDER : the folder's files as one artifact of the run that is still going on
import { readdirSync } from 'node:fs';
import { join } from 'node:path';

const m = await import('@actions/artifact');
const Client = m.DefaultArtifactClient ?? m.default.DefaultArtifactClient;
const [name, dir] = process.argv.slice(2);
const files = readdirSync(dir, { recursive: true, withFileTypes: true })
  .filter((e) => e.isFile())
  .map((e) => join(e.parentPath ?? e.path, e.name));
const { id } = await new Client().uploadArtifact(name, files, dir, { retentionDays: 14, compressionLevel: 1 });
if (!id) throw new Error('no artifact id');
