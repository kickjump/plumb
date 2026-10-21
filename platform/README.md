# Plumb platform

The public evidence API: a Cloudflare Worker that stores uploads once, by SHA-256, in R2,
records them in D1, and weighs them on the verification ladder. Shapes come from the Plumb
contract (`../schemas`, `../src/contract.ts`), and requests are validated against it.

| Endpoint                        | Does                                                                 |
| ------------------------------- | -------------------------------------------------------------------- |
| `POST /v1/evidence`             | Upload a file (raw body; see below). Returns its `Evidence` record   |
| `GET /v1/evidence/:sha256`      | The record                                                           |
| `GET /v1/evidence/:sha256/file` | A public copy with metadata stripped (JPEG, PNG only)                |
| `GET /v1/cases`                 | Case ids and titles                                                  |
| `GET /v1/cases/:id`             | The case, with uploaded evidence and claims merged in                |
| `GET /v1/cases/:id/evidence`    | Evidence for a case                                                  |
| `POST /v1/cases/:id/claims`     | Add a claim (contract `Claim` JSON) citing one of the case's sources |

Uploads stream straight into R2 while the Worker hashes them, so large files are never held in
memory. The body is the file itself, with:

- `content-type`: the media type
- `content-length`: required, at most 100 MB
- `x-plumb-case`: the case id
- `x-plumb-sha256`: the file's SHA-256; the upload is rejected if the stream hashes differently
- `x-plumb-declared`: optional base64url JSON `Declared` (claimed time, place, source URL)

`plumb evidence add <file> --case <id> --api <url>` does all of this.

## What is kept private

Embedded metadata is read for the metadata rung (capture time, device, GPS position) and the
position is stored in a private column that no endpoint returns. Public copies of images are
served with EXIF, XMP, IPTC, comments and PNG text chunks removed. Video and other formats are
not served publicly until their metadata can be stripped too.

## Develop

```bash
pnpm install
pnpm types      # regenerate worker-configuration.d.ts after changing wrangler.jsonc
pnpm migrate    # apply migrations to the local D1
pnpm seed       # load ../cases into the local D1
pnpm dev        # http://localhost:8787
pnpm test       # runs inside the Workers runtime
```

## Deploy

Needs a Cloudflare login (`wrangler login`), so it is a manual step:

```bash
wrangler r2 bucket create plumb-evidence
wrangler d1 create plumb                 # put the database_id into wrangler.jsonc
wrangler d1 migrations apply plumb --remote
node scripts/seed.ts > seed.sql && wrangler d1 execute plumb --remote --file seed.sql
wrangler deploy
```

## Not built yet

Rungs 3 to 6 (physics, corroboration, recycling, synthetic detectors) are recorded as `not-run`.
There is no account system: writes are rate-limited per IP.
