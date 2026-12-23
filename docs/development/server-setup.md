# Setting up the account service, step by step

A deployment of `server/` (ADR-032) for a maintainer starting without a
domain, with free plans where they exist: a domain from a registrar,
**Brevo** for mail (SMTP, ADR-044), a **Google Cloud free-tier e2-micro**
VM, **Caddy** for HTTPS (ADR-045), encrypted backups in **Backblaze B2**
(ADR-047). Background and the reasons for each
setting: [server.md](server.md).

The maintainer followed this guide on 2026-11-17 for
`https://accounts.sotyware.com`; the notes below record what differed from
the first draft. Provider menus change: where a step names a menu, look
for the closest match and record here what differed.

Throughout, `example.com` stands for your domain, `accounts.example.com`
for the service's address, `you@example.org` for your own mailbox and
`<VM IP>` for the VM's external address. **Replace every placeholder,**
including in the Caddyfile (step 9): a leftover `example.com` makes Caddy
request a certificate for someone else's domain.

## What you end up with

| Piece | Where | Cost |
| --- | --- | --- |
| Domain `example.com` | a registrar (step 1) | about €10–15 a year |
| Mail from `no-reply@example.com` | Brevo free plan (300 mails a day) | free |
| Service at `https://accounts.example.com` | Google Cloud e2-micro VM in a US free-tier region | free within the free tier |
| HTTPS certificate | Let's Encrypt, through Caddy | free |
| Encrypted hourly backups, kept 30 days | a Backblaze B2 bucket with Object Lock (step 11) | free within B2's 10 GB |
| An email when backups stop | healthchecks.io free plan (step 11) | free |
| An email when the service is down | a scheduled GitHub workflow, optionally also healthchecks.io (step 16) | free |

The free tier's VM is in the US, so the account data (email, device
names, encrypted vaults) are stored there; the privacy notice must say so.

## 1. Buy a domain

1. Pick a registrar that sells at or near cost and includes DNS:
   **Cloudflare Registrar** (at cost; DNS at Cloudflare; Brevo can set its
   records there automatically) or **Porkbun**. A `.com` is about
   $10–11 a year; avoid "first year" discounts that renew expensively.
2. Buy the domain, turn on auto-renewal and the registrar's WHOIS privacy.
3. Find the DNS page for the domain; you will add records there in steps
   2 and 5. At Cloudflare, every record you add for this guide must be
   **DNS only** (grey cloud), not proxied.

## 2. Set up Brevo for sending mail

1. Create a free account at brevo.com. Brevo may ask for details about
   your use and review the account before it can send; answer that it
   sends account verification codes and security notices for an app.
2. **Authenticate the domain:** in Brevo's settings, under *Senders,
   Domains & Dedicated IPs* → *Domains*, add `example.com` and choose to
   authenticate it. Brevo shows DNS records (a `brevo-code` TXT record,
   DKIM records and a DMARC record). Add each exactly as shown on your
   registrar's DNS page (at Cloudflare, Brevo can add them itself), then
   press *Verify* in Brevo. DNS can take minutes to an hour. In the
   *Name* field, type only the part before your domain (`brevo1._domainkey`,
   not `brevo1._domainkey.example.com`); keep one SPF and one DMARC record.
3. **Add the sender** `no-reply@example.com` under *Senders* (name:
   `sotyware`).
4. **Create an SMTP key:** under *SMTP & API* → *SMTP*, note the server
   (`smtp-relay.brevo.com`), the port (587) and your **login** (an address
   Brevo shows there, not your account email), then generate an **SMTP
   key**. Copy it once into your password manager: it is the
   `SOTYWARE_SMTP_PASSWORD`. Never commit it or paste it into a chat.

**Authorised IPs:** Brevo accepts SMTP only from IP addresses you have
authorised. A new address is refused with `525 5.7.1 Unauthorized IP
address`, and Brevo mails you a link to authorise it; or add it under your
account name → *Security* → *Authorised IPs*. Authorise your own address
for step 3 and the VM's for step 7. sotyware's own deployment has this
blocking turned off since 2026-11-17, to let a mail client send as
`privacy@sotyware.com` through Brevo
([server.md](server.md#the-privacy-address)); the steps that authorise
an address then change nothing.

## 3. Check mail from this computer first

Before any server exists, check that Brevo accepts mail from sotyware.
In WSL, from the repository:

```bash
cd server && cargo build --release --locked
```

```bash
export SOTYWARE_SMTP_HOST=smtp-relay.brevo.com SOTYWARE_SMTP_USERNAME='<login from step 2.4>' SOTYWARE_MAIL_FROM='sotyware <no-reply@example.com>'
```

```bash
read -rs SOTYWARE_SMTP_PASSWORD && export SOTYWARE_SMTP_PASSWORD
```

(type or paste the SMTP key, then Enter; `read -s` keeps it out of the
screen and the shell history)

```bash
./target/release/sotyware-server send-test-mail you@example.org
```

Expected: `the relay smtp-relay.brevo.com:587 accepted the test mail`, and
a mail "sotyware test mail" in your inbox. If it went to spam, the domain
authentication of step 2.2 is not complete yet. If the relay refused, the
command prints its answer (wrong login or key, unverified sender, an IP
not yet authorised, account not yet activated).

## 4. Create the VM at Google Cloud

The first draft of this guide used Oracle Cloud's Always Free tier; on
2026-11-17 its EU region had no capacity for either free shape (`Out of
capacity for shape VM.Standard.A1.Flex` and `…E2.1.Micro`), so the
maintainer used Google Cloud's free tier instead.

1. Sign up at cloud.google.com/free. A card is asked for verification.
   New accounts get a 90-day trial credit; when it ends, **activate the
   full account** when asked, or the VM is stopped. The free tier stays
   free on a full account.
2. **Budget alert:** *Billing* → *Budgets & alerts* → *Create budget*,
   amount 1, alerts at 50, 90 and 100 %.
3. *Compute Engine* → *VM instances* (enable the Compute Engine API the
   first time) → *Create instance*. The free tier covers only these exact
   choices:

   | Setting | Choose |
   | --- | --- |
   | Region | **us-central1**, **us-east1** or **us-west1** (no other) |
   | Machine | series **E2**, type **e2-micro** (2 shared vCPUs, 1 GB) |
   | Boot disk | **Ubuntu 24.04 LTS (x86/64, amd64)**, type **Standard persistent disk** (the default *Balanced* is billed), **30 GB** |
   | Snapshot schedule | **none** (snapshot storage is billed; step 11 backs up the database itself) |
   | Firewall | ✔ **Allow HTTP traffic**, ✔ **Allow HTTPS traffic** |
   | Networking | as offered (an ephemeral external IPv4) |

   The form's monthly estimate shows the e2-micro's list price (about
   $6): **it does not subtract the free tier**, which appears on the bill
   as a matching credit. The disk line must show $0.00. Two days later,
   check *Billing* → *Reports*: the net cost must be 0.
4. **SSH key:** in WSL, `ssh-keygen -t ed25519` if `~/.ssh/id_ed25519.pub`
   does not exist, then paste the contents of that `.pub` file under the
   VM's *Edit* → *Security and access* → *SSH keys* → *Add item*. The
   username is the end of the key (`<user>@…`).
5. Note the VM's **External IP**, then log in: `ssh <user>@<VM IP>` (answer
   `yes` to the fingerprint question the first time).
6. Keep the system updated automatically. Right after the first boot the
   VM runs its own package updates; a `Waiting for cache lock` message
   means waiting for them (minutes on an e2-micro), not interrupting:

   ```bash
   sudo apt update && sudo apt full-upgrade -y && sudo apt install -y unattended-upgrades
   ```

7. Add 1 GB of swap as a margin for the 1 GB of memory:

   ```bash
   sudo fallocate -l 1G /swapfile && sudo chmod 600 /swapfile && sudo mkswap /swapfile && sudo swapon /swapfile && echo '/swapfile none swap sw 0 0' | sudo tee -a /etc/fstab
   ```

Google's Ubuntu image has no firewall on the VM itself; the two firewall
boxes of step 4.3 open ports 80 and 443.

## 5. Point the name at the VM

On the registrar's DNS page add an **A record**: name `accounts`, value
the VM's external IP (at Cloudflare: DNS only). Check from WSL after a few
minutes:

```bash
getent hosts accounts.example.com
```

## 6. Build in WSL and install on the VM

The e2-micro is too small to compile the service, so build it in WSL
(Ubuntu 24.04 on x86-64, like the VM; the binary needs glibc 2.34 or
later):

```bash
cd server && cargo build --release --locked
```

```bash
scp target/release/sotyware-server <user>@<VM IP>:
```

On the VM, a system user, its data folder and the binary:

```bash
sudo useradd --system --home-dir /var/lib/sotyware --shell /usr/sbin/nologin sotyware
```

```bash
sudo install -d -o sotyware -g sotyware -m 700 /var/lib/sotyware /var/lib/sotyware/backups
```

```bash
sudo install -m 755 ~/sotyware-server /usr/local/bin/sotyware-server && rm ~/sotyware-server
```

Compare `sha256sum /usr/local/bin/sotyware-server` with the same command
on the file in WSL.

## 7. Configure it

Create the settings file, readable by root only (systemd reads it before
starting the service as `sotyware`):

```bash
sudo install -d -m 700 /etc/sotyware && sudo install -m 600 /dev/null /etc/sotyware/server.env && sudo nano /etc/sotyware/server.env
```

Contents (your values in place of the placeholders):

```ini
SOTYWARE_SERVER_DB=/var/lib/sotyware/server.sqlite3
SOTYWARE_SERVER_ADDR=127.0.0.1:8787
SOTYWARE_SERVER_TRUST_PROXY=1
SOTYWARE_SMTP_HOST=smtp-relay.brevo.com
SOTYWARE_SMTP_PORT=587
SOTYWARE_SMTP_SECURITY=starttls
SOTYWARE_SMTP_USERNAME=<login from step 2.4>
SOTYWARE_SMTP_PASSWORD=<SMTP key from step 2.4>
SOTYWARE_MAIL_FROM="sotyware <no-reply@example.com>"
```

Keep the double quotes on the last line (`<` and `>` would otherwise break
it). Authorise the VM's IP at Brevo (step 2), then check mail from the VM
with exactly these settings:

```bash
sudo sh -c 'set -a; . /etc/sotyware/server.env; exec /usr/local/bin/sotyware-server send-test-mail you@example.org'
```

## 8. Run it as a service

```bash
sudo nano /etc/systemd/system/sotyware-server.service
```

```ini
[Unit]
Description=sotyware account service
After=network-online.target
Wants=network-online.target

[Service]
User=sotyware
Group=sotyware
EnvironmentFile=/etc/sotyware/server.env
ExecStart=/usr/local/bin/sotyware-server serve
Restart=on-failure
NoNewPrivileges=yes
ProtectSystem=strict
ProtectHome=yes
PrivateTmp=yes
ReadWritePaths=/var/lib/sotyware

[Install]
WantedBy=multi-user.target
```

```bash
sudo systemctl daemon-reload && sudo systemctl enable --now sotyware-server
```

```bash
journalctl -u sotyware-server -n 20
```

Expected: `mail delivery through smtp-relay.brevo.com:587 (StartTls)` and
`listening on 127.0.0.1:8787`. If it says mail delivery is off, the
settings file was not read. `curl -sS http://127.0.0.1:8787/healthz` on
the VM answers `{"status":"ok",…}`.

## 9. Put HTTPS in front with Caddy

```bash
sudo apt install -y caddy
```

```bash
sudo nano /etc/caddy/Caddyfile
```

Replace its contents with (your name on the first line):

```text
accounts.example.com {
    reverse_proxy 127.0.0.1:8787 {
        header_up X-Forwarded-For {remote_host}
    }
    header Strict-Transport-Security "max-age=31536000"
}
```

```bash
sudo systemctl reload caddy
```

Caddy gets a Let's Encrypt certificate on its own; this needs step 5's
DNS record and ports 80 and 443 open. Until it has one, HTTPS fails with
`tlsv1 alert internal error`; `journalctl -u caddy -n 40` shows why
(look for the name it requested: it must be yours).

## 10. Check it end to end

From WSL:

```bash
curl -sS https://accounts.example.com/healthz
```

Expected: `{"api":"v1","database":"ok","status":"ok"}`. Then register
with your own address, either in the app (below) or with `curl`, the
password read without echo:

```bash
read -rs PW && export PW
```

```bash
curl -sS https://accounts.example.com/v1/accounts -H 'content-type: application/json' -d "{\"email\":\"you@example.org\",\"password\":\"$PW\"}"
```

Expected: `{"status":"check-your-email"}`, and within seconds a mail "Your
sotyware verification code" with an 8-digit code. Confirm it:

```bash
curl -sS https://accounts.example.com/v1/accounts/verify -H 'content-type: application/json' -d "{\"email\":\"you@example.org\",\"code\":\"<code>\",\"password\":\"$PW\"}"
```

To try the desktop app against it, a development build uses
`PRODUCTION_SERVER` (step 13) or `SOTYWARE_ACCOUNT_SERVER`:

```bash
SOTYWARE_ACCOUNT_SERVER=https://accounts.example.com npm run tauri dev
```

On Linux the app needs a Secret Service (GNOME Keyring or KWallet) to keep
the session; the WSL2 used on 2026-11-17 had none running.

## 11. Backups

Every hour the VM takes an online backup of the database, encrypts it
with [age](https://age-encryption.org) to a public key whose private half
is only with you, and uploads it to a **Backblaze B2** bucket that the VM
can add to but never delete from; a monitor emails you when an hour passes
without a successful upload. Copies stay 30 days at Backblaze and 7 days
on the VM. Why each piece: ADR-047 and
[server.md](server.md#backups-of-the-service). If the VM is lost, follow
[step 14](#14-if-the-vm-is-lost).

### 11.1 The bucket

In Backblaze's web console, preferably under a Backblaze account that
holds nothing else (the storage accounts you test sotyware with stay
apart):

1. *Buckets* → *Create a Bucket*: a unique name such as
   `sotyware-service-backups`, **Private**, **Default Encryption:
   Enable**, **Object Lock: Enable** (it can be enabled only here). The
   bucket's region is where the backups are stored; the privacy notice
   must name it.
2. On the new bucket, *Object Lock* (or *File Lock*) → default retention
   **Compliance**, **30 days**. Nobody, you included, can delete or
   change a backup during its first 30 days, so a stolen VM key cannot
   destroy them.
3. *Lifecycle Settings* → *Use custom lifecycle rules*: file name prefix
   `server/`, **days from uploading to hiding 31**, **days from hiding to
   deleting 1**. This removes copies once their lock has ended.
4. Note the bucket's **Endpoint** shown on the bucket list, for example
   `s3.eu-central-003.backblazeb2.com`; the region is the part after
   `s3.` (`eu-central-003`).
5. *Application Keys* → *Add a New Application Key*: name
   `sotyware-backup-writer`, **only this bucket**, type of access **Write
   Only**, no file name prefix, no duration. Copy the **keyID** and the
   **applicationKey**; the key is shown once.

### 11.2 The encryption key (in WSL, never on the VM)

```bash
sudo apt install -y age
```

```bash
age-keygen -o ~/sotyware-backup-identity.txt
```

The command prints the public key (`Public key: age1…`), which goes to
the VM. The file holds the private key, which decrypts every backup:
**without it the backups are useless, and with it anyone who gets the
bucket's contents can read them.** Store its contents in your password
manager and on paper, then remove the file from WSL:

```bash
rm ~/sotyware-backup-identity.txt
```

### 11.3 The monitor

At [healthchecks.io](https://healthchecks.io) (free plan): *Add Check*,
name `sotyware backups`, **period 1 hour**, **grace 1 hour**, email
notifications to you. Copy its ping URL (`https://hc-ping.com/…`).
Without a monitor nobody notices when backups stop; the setting is
optional for the script but not for this guide.

### 11.4 Install on the VM

From WSL, copy the script and the two units:

```bash
scp server/ops/sotyware-backup server/ops/sotyware-backup.service server/ops/sotyware-backup.timer <user>@<VM IP>:
```

On the VM:

```bash
sudo apt install -y age
```

```bash
sudo install -m 755 ~/sotyware-backup /usr/local/bin/sotyware-backup && sudo install -m 644 ~/sotyware-backup.service ~/sotyware-backup.timer /etc/systemd/system/ && rm ~/sotyware-backup ~/sotyware-backup.service ~/sotyware-backup.timer
```

The settings file, readable by root only:

```bash
sudo install -m 600 /dev/null /etc/sotyware/backup.env && sudo nano /etc/sotyware/backup.env
```

```ini
SOTYWARE_BACKUP_S3_ENDPOINT=https://s3.<region>.backblazeb2.com
SOTYWARE_BACKUP_S3_REGION=<region>
SOTYWARE_BACKUP_BUCKET=<bucket name>
SOTYWARE_BACKUP_KEY_ID=<keyID from 11.1>
SOTYWARE_BACKUP_KEY=<applicationKey from 11.1>
SOTYWARE_BACKUP_AGE_RECIPIENT=<age1… from 11.2>
SOTYWARE_BACKUP_PING_URL=<ping URL from 11.3>
```

Keep a copy of these lines in your password manager too: rebuilding the
VM (step 14) needs them, and the key cannot be shown again.

If the first draft of this step is installed (a timer that kept copies
on the VM only), the new unit files have just replaced it. Start the
timer and run one backup now:

```bash
sudo systemctl daemon-reload && sudo systemctl enable --now sotyware-backup.timer && sudo systemctl start sotyware-backup.service
```

```bash
journalctl -u sotyware-backup -n 5 --no-pager
```

The last line must read `sotyware-backup: uploaded server/server-….sqlite3.age (… bytes before encryption)`;
the file appears under *Browse Files* in the bucket, and the check at
healthchecks.io turns green. A failure names its cause (a refused key
shows the bucket's answer) and the monitor reports it.

### 11.5 Check that a backup can be restored

Do this once now, then monthly (a calendar reminder). In the bucket's
*Browse Files*, download the newest `server/server-….sqlite3.age` into
WSL (Backblaze's console names the download after its folder too:
`server_server-<time>.sqlite3.age`), then:

```bash
mkdir -m 700 ~/sotyware-drill && nano ~/sotyware-drill/identity.txt
```

Paste the private key from 11.2 (the whole `AGE-SECRET-KEY-…` line) and
save. Decrypt:

```bash
age -d -i ~/sotyware-drill/identity.txt -o ~/sotyware-drill/server.sqlite3 ~/Downloads/server_server-<time>.sqlite3.age
```

Then, in the repository:

```bash
SOTYWARE_SERVER_DB=$HOME/sotyware-drill/restored.sqlite3 server/target/release/sotyware-server restore $HOME/sotyware-drill/server.sqlite3
```

`restored …` means the copy passed its integrity check and the service
can open it. Delete the folder and the download afterwards; they hold the
private key, email addresses and password hashes:

```bash
rm -rf ~/sotyware-drill
```

```bash
rm -f ~/Downloads/server_server-*.sqlite3.age
```

Two commands, because zsh cancels a whole command when a pattern matches
nothing, so one line could leave the private key behind.

## 12. Updating the service

Each release deploys the service by itself once step 15 is set up. By
hand, in WSL:

```bash
git pull && cd server && cargo build --release --locked && scp target/release/sotyware-server <user>@<VM IP>:
```

On the VM:

```bash
sudo install -m 755 ~/sotyware-server /usr/local/bin/sotyware-server && rm ~/sotyware-server && sudo systemctl restart sotyware-server
```

When `server/ops/` changed, copy and install its files again as in
step 11.4 (without the settings file).

## 13. Connect release builds

Release builds talk only to the address compiled into them
(`PRODUCTION_SERVER` in `src-tauri/src/account/mod.rs`); since 2026-11-17
it is `https://accounts.sotyware.com` (ADR-045). Test-profile builds never
use it: a desktop test reaches only a service its run names in
`SOTYWARE_ACCOUNT_SERVER`. `v0.1.2` (2026-11-17) is the first release
that uses it; the privacy notice is in effect since then, and the external
review [server.md](server.md#external-gates) asks for is still open.

## 14. If the VM is lost

What survives: the backups at Backblaze (at most an hour old), and on
every enrolled computer its synced storage accounts and backup jobs.
Accounts registered after the last backup must register again; vault
changes after it come back when each device syncs.

1. Create a new VM and set it up by steps 4 to 9 (step 6 also creates
   `/var/lib/sotyware/backups`). Point the `accounts` DNS record at the
   new address (step 5) and replace the old address with it among Brevo's
   authorised IPs (step 2).
2. Download and decrypt the newest backup in WSL as in step 11.5 (without
   the `restore` command), then copy it to the VM:

   ```bash
   scp ~/sotyware-drill/server.sqlite3 <user>@<VM IP>:restore.sqlite3
   ```

3. On the VM, restore it with the service stopped:

   ```bash
   sudo install -o sotyware -g sotyware -m 600 ~/restore.sqlite3 /var/lib/sotyware/restore.sqlite3 && rm ~/restore.sqlite3
   ```

   ```bash
   sudo systemctl stop sotyware-server && sudo -u sotyware env SOTYWARE_SERVER_DB=/var/lib/sotyware/server.sqlite3 /usr/local/bin/sotyware-server restore /var/lib/sotyware/restore.sqlite3 && sudo systemctl start sotyware-server
   ```

   ```bash
   sudo rm /var/lib/sotyware/restore.sqlite3
   ```

4. Check `https://accounts.example.com/healthz` and sign in from the
   desktop app with an existing account.
5. Set up step 11.4 again (same bucket, key, recipient and monitor; the
   values are in your password manager if you kept `backup.env` there,
   otherwise create a new key in 11.1). Delete the decrypted copy in WSL
   (`rm -rf ~/sotyware-drill`).

## 15. Deploy from GitHub on each release

Since 2026-12-03 (ADR-061) `release.yml` installs the service itself: for
each real release, after the builds and before the release is published,
its `server` job builds `server/` on Ubuntu 24.04 (the VM's system: the
binary needs the VM's glibc or older), sends it over SSH to the VM and
checks `https://accounts.sotyware.com/healthz` from outside. A failure
stops the release. On the VM, `server/ops/sotyware-deploy` (the only
thing the key can run) checks the binary's SHA-256 and that it starts,
does nothing if it is already installed, runs an encrypted backup off the
host (step 11), stops the service, copies the database, installs the new
binary (keeping the old one as `sotyware-server.previous`) and starts it.
If `/healthz` does not answer within 30 s it puts back the old binary
and the database copy, starts it again and fails. The last five copies
stay in `/var/lib/sotyware/backups/pre-deploy-*.sqlite3`.

Once, before the first release that should deploy:

1. **Check that GitHub's runners can reach SSH.** Google's default
   network has the firewall rule `default-allow-ssh` (port 22 from
   anywhere); if you removed or narrowed it, GitHub's runners (addresses
   that change) cannot connect. With it open, password logins stay off
   (Google's images allow keys only).
2. **On the VM:** a user that can do only this, and the script (copy it
   first from WSL: `scp server/ops/sotyware-deploy <user>@<VM IP>:`):

   ```bash
   sudo useradd --create-home --shell /bin/sh sotyware-deploy && sudo passwd -l sotyware-deploy
   ```

   ```bash
   sudo install -m 755 -o root -g root ~/sotyware-deploy /usr/local/sbin/sotyware-deploy && rm ~/sotyware-deploy
   ```

   ```bash
   echo 'sotyware-deploy ALL=(root) NOPASSWD: /usr/local/sbin/sotyware-deploy' | sudo tee /etc/sudoers.d/sotyware-deploy && sudo chmod 440 /etc/sudoers.d/sotyware-deploy && sudo visudo -c
   ```

   (`/bin/sh` runs the forced command below; the key can run nothing
   else, and the account has no password.)
3. **A key for it, in WSL** (no passphrase: the workflow uses it
   unattended; it never leaves WSL and GitHub):

   ```bash
   ssh-keygen -t ed25519 -N '' -C sotyware-deploy -f ~/.ssh/sotyware-deploy
   ```

   On the VM, allow the public half only for the forced command (paste
   the contents of `~/.ssh/sotyware-deploy.pub` in place of `<public key>`):

   ```bash
   sudo install -d -o sotyware-deploy -g sotyware-deploy -m 700 /home/sotyware-deploy/.ssh && echo 'restrict,command="sudo -n /usr/local/sbin/sotyware-deploy \"$SSH_ORIGINAL_COMMAND\"" <public key>' | sudo tee /home/sotyware-deploy/.ssh/authorized_keys && sudo chown sotyware-deploy: /home/sotyware-deploy/.ssh/authorized_keys && sudo chmod 600 /home/sotyware-deploy/.ssh/authorized_keys
   ```

   Google's guest agent manages only keys set in the console or metadata,
   not this file. Check from WSL: `ssh -i ~/.ssh/sotyware-deploy sotyware-deploy@<VM IP> hello`
   must print `sotyware-deploy: usage: deploy <sha256 of the binary>, …`.
4. **The VM's host key**, so the workflow trusts only this VM. In WSL:

   ```bash
   ssh-keyscan -t ed25519 <VM IP>
   ```

   Compare its fingerprint with the VM's own, `ssh-keygen -lf /etc/ssh/ssh_host_ed25519_key.pub`
   on the VM, against `ssh-keyscan -t ed25519 <VM IP> | ssh-keygen -lf -`
   in WSL; they must be the same.
5. **On GitHub:** *Settings* → *Environments* → *New environment*
   `server-deploy`. *Deployment branches and tags*: **Selected branches
   and tags**, add the tag rule `v*` and nothing else (the release refuses
   to start otherwise). Add the environment secrets
   `SOTYWARE_DEPLOY_SSH_KEY` (the whole of `~/.ssh/sotyware-deploy`) and
   `SOTYWARE_DEPLOY_KNOWN_HOSTS` (the line `ssh-keyscan` printed), and the
   environment variable `SOTYWARE_DEPLOY_TARGET` (`sotyware-deploy@<VM IP>`).
   Never store the key as a repository secret: every workflow could read
   it, and the release refuses to start.

When `sotyware-deploy` itself changes, install it again by hand as in
point 2; the workflow sends only the service binary. Step 12 (by hand)
still works, for example to deploy without a release.

## 16. Uptime monitoring

`.github/workflows/uptime.yml` checks the service from outside every 15
minutes (ADR-070): `/healthz`, its database, and a certificate valid for
14 more days, three tries a minute apart. It needs nothing on the VM.

1. **GitHub's mail:** a failed scheduled run is mailed to whoever last
   changed the workflow's schedule. Check *Settings* (your account) →
   *Notifications* → *Actions*: **Send notifications for failed workflows
   only**, by email. Start it once by hand (*Actions* → *uptime* → *Run
   workflow*) and see it pass.
2. **Optional, a second alarm** (also alerts when GitHub stops running the
   schedule, which it does after 60 days without activity in the
   repository): at healthchecks.io, *Add Check*, name `sotyware uptime`,
   **period 15 minutes**, **grace 30 minutes**, email notifications to
   you. Copy its ping URL, then on GitHub *Settings* (the repository) →
   *Secrets and variables* → *Actions* → *New repository secret*
   `SOTYWARE_UPTIME_PING_URL`. The next run pings it; a failing run pings
   its `/fail` with the reason, so healthchecks.io mails at once.

To check by hand from any computer: `bash server/ops/sotyware-uptime
https://accounts.example.com`.

## 17. Move the service to a NAS

Once the NAS is set up (ADR-080). **Not done yet, and not rehearsed on a
NAS.** Before starting:

- A release with the server package must be installed on every computer, and
  the server on the NAS must have the same version as the VM's or a newer
  one (an older one refuses the newer database).
- **Other people's accounts:** they cannot reach a NAS at home and would
  stop syncing. Check who uses the service, tell them, and decide whether the
  VM stays on for them.
- [privacy.md](../user/privacy.md) names the VM's host, its backups and
  Brevo; it must change with the move.

1. Set the NAS up as in [nas-server.md](../user/nas-server.md#set-it-up),
   steps 1 to 5, then stop the project.
2. On the VM, stop the service, so that no session changes after the copy
   (a refresh token used twice ends its session), and take the copy. The
   service's user writes it into its own data folder:

   ```bash
   sudo systemctl stop sotyware-server
   sudo -u sotyware env SOTYWARE_SERVER_DB=/var/lib/sotyware/server.sqlite3 /usr/local/bin/sotyware-server backup /var/lib/sotyware/move.sqlite3
   ```

3. Bring the file to the NAS over SSH, by way of a computer you trust: it
   holds email addresses and password hashes. In the project's folder on the
   NAS, with the project stopped:

   ```bash
   sudo docker compose run --rm -T server restore - < move.sqlite3
   ```

4. Start the project. On each computer: **Account** › **Server** › **Use my
   own server…**. It stays signed in. Press **Sync now** and check a change
   from one computer on the other.
5. Only then turn off what belongs to the VM:

   ```bash
   gh variable set SOTYWARE_SERVER_ON_VM --repo casualsoty/sotyware --body false
   ```

   Releases then no longer deploy to the VM and `uptime.yml` no longer checks
   it. Pause the healthchecks.io checks of the uptime (ADR-070) and the
   backup (ADR-047).
6. Delete every `move.sqlite3`. Keep the stopped VM and its last backups for
   some weeks. **To go back:** start the service on the VM, choose **Use
   sotyware's service** in the app and set the variable to `true`. Computers
   that synced with the NAS meanwhile may have to sign in again.
