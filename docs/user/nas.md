# Using a NAS as cloud storage

sotyware can use a NAS on your home network, such as a UGREEN DXP2800,
like any other storage provider: browse it, upload and download, manage
files, keep backups in it and sync a folder with it (ADR-072,
[design](../architecture/cloud-storage.md#requests)). sotyware talks to the
NAS through the S3 API, the same way it talks to Backblaze B2 or Hetzner, so
the NAS has to run an **S3-compatible server**.

To run sotyware's own server for accounts and sync on the NAS, see
[nas-server.md](nas-server.md).

Not tried against a real NAS yet: only the rules below are tested
([limitations](../status/limitations.md#a-nas-on-your-network-adr-072)).

## What the NAS needs

- **An S3 server.** sotyware found no S3 server built into UGOS Pro, the
  DXP2800's system; it runs Docker containers, and S3 servers made for
  this, such as MinIO or Garage, run in a container. Give the server a
  shared folder on the NAS's disks to keep its data in, and note the port
  it listens on (MinIO: 9000).
- **A bucket** for sotyware, created in the S3 server (bucket names are 3
  to 63 lowercase letters, digits, `-` and `.`).
- **An access key** (key ID and secret) that may use that bucket. A key
  for that bucket only is safer than the server's administrator key.
- **An address that does not change**: reserve one for the NAS in your
  router, or use its local name (for example `dxp2800.local`).

## Add it in sotyware

1. **Cloud Storage** › **Add account**, provider **NAS on your network**.
2. **Bucket**: the bucket you created.
3. **Region**: the region the S3 server was set up with. MinIO uses
   `us-east-1` unless told otherwise; Garage uses the `s3_region` of its
   configuration (`garage` in its examples).
4. **Endpoint**: `http://` or `https://`, the NAS's address and the
   server's port, nothing after it: `http://192.168.1.20:9000`,
   `http://dxp2800.local:9000`.
5. The access key ID and secret. sotyware keeps them in your operating
   system's credential store, as for every account.
6. **Save**, then **Check connection**.

## Plain http or https

On your home network sotyware accepts plain `http` for a private address
(`192.168.x.x`, `10.x.x.x`, `172.16.x.x` to `172.31.x.x`, `169.254.x.x`,
private IPv6) or a local name (no dot, or ending in `.local`, `.lan`,
`.home.arpa` or `.internal`). The secret key is never sent (each request is
signed with it), but your files travel unencrypted on your network: anyone
who can watch your home network's traffic could read them.

For anything else sotyware requires `https`, so a NAS reached over the
internet must use `https`. A certificate the NAS made for itself
(self-signed) is refused until your operating system trusts it: sotyware
checks certificates against the operating system's own list, so add the
NAS's certificate (or the authority that signed it) there, or give the NAS
a certificate from a public authority such as Let's Encrypt.

## Things to know

- **Usage, no costs.** The bucket's **Usage & costs** tab measures what
  it holds; there is no estimate, since nothing is billed.
- **What the server guarantees is unknown** to sotyware: it treats the
  NAS like any S3-compatible service, so the account form lists Amazon
  S3's behaviour as *assumed*. Versioning and Object Lock depend on the
  server and how its bucket is set up.
- **A NAS is one device in one place.** Fire, theft or a failing disk
  pair can take everything on it. Keep a backup of what matters outside
  it: a sotyware backup job can copy the NAS's bucket into a bucket at a
  provider, or the other way round (see [recovery.md](recovery.md)).
- **Away from home** the local address does not work. Reach the NAS
  through a VPN that routes your home network (then its local address
  works as at home), or over `https` with a public name.
