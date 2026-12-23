# Running the sotyware server on a NAS

The sotyware server keeps your account and its end-to-end encrypted sync.
It can run on a NAS at home, such as a UGREEN DXP2800, instead of at
`accounts.sotyware.com` (ADR-080). Your computers then sync while they are
on your home network; elsewhere everything keeps working and syncs once you
are back.

**Not tried on a real NAS yet**: the server ran in Docker on a computer
only, and the names of UGOS's menus below come from UGREEN's guides
([limitations](../status/limitations.md#the-server-on-a-nas-adr-080)).

It needs a NAS with an Intel or AMD processor (the DXP2800 has one) and
Docker. This is the server for accounts and sync only; to store files on
the NAS, see [nas.md](nas.md).

## Set it up

1. **Give the NAS a fixed address**: reserve one for it in your router, for
   example `192.168.1.20`.
2. **Download** two files of the same
   [release](https://github.com/casualsoty/sotyware/releases):
   `sotyware-server_<version>_docker_amd64.tar.gz` and
   `sotyware-server_compose.yaml`.
3. **Import the image**: on the NAS, open Docker › Image and import the
   `.tar.gz` file. (Over SSH: `sudo docker load -i <file>`.)
4. **Create the project**: Docker › Project › Create, name `sotyware`, and
   paste the contents of `sotyware-server_compose.yaml`. Between the quotes
   of `SOTYWARE_SERVER_ADMIN_EMAIL` write your sotyware account's email
   address: only that account can update the server. Then deploy it.
5. **Copy the fingerprint** from the container's log (Docker › Container ›
   `sotyware-server` › Log): 16 groups like `62DB-DB04-…`.
6. **Connect each computer**: in sotyware, **Account** › **Server** › **Use
   my own server…**, enter the NAS's address and the fingerprint, then
   **Connect**.

A new server knows no accounts. Move the old server's data first
([for the maintainer](../development/server-setup.md#17-move-the-service-to-a-nas)),
or create an account.

### Codes by email

The server sends the codes for a new account or a forgotten password by
email only if it has a mail relay: put the `SOTYWARE_SMTP_*` settings
([list](../development/server.md#configuration)) in a file `sotyware.env`
beside the project's compose file, readable by the administrator only.
Without one, read the code on the NAS, over SSH:

```bash
sudo docker exec sotyware-server /sotyware-server outbox
```

## Keep it safe

- **Do not forward port 8788** in your router and do not publish it through
  the NAS's remote access. If the NAS's firewall is on, allow the port for
  your home network only.
- **The fingerprint** is how sotyware recognises your server: the
  connection is encrypted, and any other machine at that address is
  refused. Copy it from the NAS itself, never from a message.
- **Turn SSH off** on the NAS again when you do not need it.
- The server sees your email address, your computers' names and when they
  sync. Notes, settings and storage keys stay encrypted with a key only
  your computers and your recovery key have. **Keep the recovery key**.

## Update it

At home, open **Account** › **Server**. When a newer version exists, the
administrator's account sees **Update server**. sotyware downloads it from
the GitHub release, checks its signature and sends it to the server, which
checks it again, copies its database, restarts and goes back to the old
version by itself if the new one does not start.

There is no need to touch Docker for this. Import a newer image only when a
release's notes ask for it.

## Backups

The server copies its database every day and keeps 14 copies, and 5 from
before updates, **in the same volume on the same NAS**. They do not survive
the loss of the NAS or of the Docker volume. Your computers keep their own
copy of what they sync, but copy the backups elsewhere now and then:

```bash
sudo docker cp sotyware-server:/data/backups ./sotyware-server-backups
```

To put a copy back, stop the project first, then, in the project's folder:

```bash
sudo docker compose run --rm -T server restore - < server-<time>.sqlite3
```

and start it again. Never delete the project's volume (`sotyware_data`): it
holds the accounts and the certificate behind the fingerprint.

## When something is wrong

- **"another fingerprint"**: the machine at this address is not the one you
  connected to. Compare with the container's log. It changes only if the
  volume was deleted or made anew.
- **Cannot be reached**: you are not on the home network, the container is
  not running, or the NAS's address changed.
- **Back to sotyware's service**: **Account** › **Server** › **Use
  sotyware's service**, as long as that service runs.
