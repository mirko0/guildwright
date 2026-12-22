# Running Guildwright on a server

For Ubuntu or Debian with systemd, nginx, certbot and a domain name. The examples use `guildwright.example.com`.

| What | Where |
|---|---|
| Program, setup script, nginx template | `/opt/guildwright` |
| Settings and secrets (root only) | `/etc/guildwright/env` |
| Database (SQLite) | `/var/lib/guildwright/guildwright.db` |
| Daily backups, last 7 days | `/var/lib/guildwright/backups` |
| Service | `guildwright`, on `127.0.0.1:8110` |

## Build

On the server itself, with Rust installed:

```bash
cargo build --release --locked
```

From another computer, [cargo-zigbuild](https://github.com/rust-cross/cargo-zigbuild) builds for a Linux server. Pick the target that fits its processor and glibc version (`ldd --version`):

```bash
cargo zigbuild --release --locked --target aarch64-unknown-linux-gnu.2.39
```

## First setup

1. Point your domain to the server.
2. In the [Discord Developer Portal](https://discord.com/developers/applications), create the application. Copy the bot token (**Bot**) and client secret (**OAuth2**), and turn off **Public Bot**.
3. Install the files, from the project folder:

```bash
sudo apt install nginx certbot python3-certbot-nginx
sudo useradd --system --home-dir /var/lib/guildwright --shell /usr/sbin/nologin guildwright
sudo install -d -m 755 /opt/guildwright
sudo install -m 755 target/release/guildwright deploy/setup.sh /opt/guildwright/
sudo install -m 644 deploy/nginx.conf /opt/guildwright/
sudo install -m 644 deploy/guildwright.service /etc/systemd/system/
sudo systemctl daemon-reload
```

4. Run the setup. It asks for the two secrets, checks them with Discord, then sets up the website, certificate and service:

```bash
sudo /opt/guildwright/setup.sh guildwright.example.com
```

5. Add the redirect and the interactions address that it prints to the Developer Portal.

If certbot asks for an e-mail address, register once with `sudo certbot register`, then run the setup again.

**Behind Cloudflare or another proxy**, nginx sees only the proxy's address, so all visitors would share one rate limit. Put the proxy's `set_real_ip_from` and `real_ip_header` lines in `/etc/nginx/cloudflare-realip.conf`.

## Change the bot token or client secret

Do this at once if either may have leaked:

1. Reset it in the Developer Portal. The old one stops working immediately.
2. Run `sudo /opt/guildwright/setup.sh` and paste the new value. Press Enter to keep the other one.

Connected AI apps stay connected.

## Contact on the privacy page

Add a line such as `CONTACT=you@example.com` to `/etc/guildwright/env`, then restart the service. It is shown publicly on `/privacy`.

## Everyday commands

- State: `systemctl status guildwright`
- Log: `sudo journalctl -u guildwright -n 50`
- Numbers for monitoring: `curl -s http://127.0.0.1:8110/metrics` (blocked from the internet)
- Stop and keep stopped: `sudo systemctl disable --now guildwright`

## Update

Build the new version, then keep the old program and a copy of the database until you know that the new one works:

```bash
sudo cp /opt/guildwright/guildwright /opt/guildwright/guildwright.previous
sudo systemctl stop guildwright
sudo cp -a /var/lib/guildwright/guildwright.db /var/lib/guildwright/before-update.db
sudo install -m 755 target/release/guildwright /opt/guildwright/guildwright
sudo systemctl start guildwright
```

Plans that were running continue after the restart.

## Restore a backup

The backups are on the same disk as the database. Copy one elsewhere now and then to survive losing the server. They hold no usable passwords or tokens, but do hold who has access to which server.

```bash
sudo ls /var/lib/guildwright/backups
sudo systemctl stop guildwright
sudo sh -c 'cd /var/lib/guildwright && mkdir -p old && mv guildwright.db* old/'
sudo sh -c 'cd /var/lib/guildwright && install -o guildwright -g guildwright -m 600 backups/guildwright-DATE.db guildwright.db'
sudo systemctl start guildwright
```

A connection made after the backup has to be made again.
