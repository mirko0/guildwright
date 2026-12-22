#!/usr/bin/env bash
# Asks for the Discord bot token and client secret, checks them, then puts Guildwright online.
# Safe to run again, for example after resetting the token; it then remembers the domain.
# Usage: setup.sh guildwright.example.com
set -euo pipefail

ROOT="${GUILDWRIGHT_TEST_ROOT:-}" # only used to test this script
ENV_FILE="$ROOT/etc/guildwright/env"
SITE="$ROOT/etc/nginx/sites-available/guildwright.conf"
LINK="$ROOT/etc/nginx/sites-enabled/guildwright.conf"
API=https://discord.com/api/v10

old() { [[ -f $ENV_FILE ]] && sed -n "s/^$1=//p" "$ENV_FILE" || true; }
fail() { echo; echo "ERROR: $*" >&2; exit 1; }
[[ $EUID -eq 0 ]] || exec sudo -- "$0" "$@"
DOMAIN="${1:-$(old PUBLIC_URL)}"
DOMAIN="${DOMAIN#https://}"
[[ $DOMAIN ]] || fail "Add your domain, for example: setup.sh guildwright.example.com"
[[ $DOMAIN =~ ^[a-z0-9.-]+$ ]] || fail "'$DOMAIN' is not a valid domain name."
umask 077

ask() { # variable, question, saved value
  local answer hint=""
  [[ -n $3 ]] && hint=" (Enter keeps the saved one)"
  read -rsp "$2$hint: " answer; echo
  answer="${answer//[[:space:]]/}"
  answer="${answer:-$3}"
  [[ $answer =~ ^[A-Za-z0-9._-]+$ ]] || fail "That is empty or has unexpected characters."
  printf -v "$1" %s "$answer"
}

echo "Guildwright setup for https://$DOMAIN"
echo "What you type stays hidden and is only sent to Discord."
echo
ask TOKEN  "Bot token (Developer Portal > Bot)" "$(old DISCORD_BOT_TOKEN)"
ask SECRET "Client secret (Developer Portal > OAuth2)" "$(old DISCORD_CLIENT_SECRET)"

# Secrets go to curl on standard input, so other users cannot see them in the process list.
echo; echo "Checking the bot token..."
app=$(printf 'header = "Authorization: Bot %s"\n' "$TOKEN" |
  curl -fsS --max-time 15 -K - "$API/applications/@me") || fail "Discord did not accept the bot token. Nothing was changed."
read -r ID KEY PUBLIC < <(python3 -c '
import json, sys
a = json.load(sys.stdin)
print(a["id"], a["verify_key"], a.get("bot_public", False))' <<<"$app") || fail "Discord's answer was not understood. Nothing was changed."
[[ $ID =~ ^[0-9]+$ && $KEY =~ ^[0-9a-f]{64}$ ]] || fail "Discord's answer was not understood. Nothing was changed."

echo "Checking the client secret..."
printf 'user = "%s:%s"\n' "$ID" "$SECRET" |
  curl -fsS --max-time 15 -o /dev/null -K - -d grant_type=client_credentials -d scope=identify "$API/oauth2/token" ||
  fail "Discord did not accept the client secret. Nothing was changed."

mkdir -p "${ENV_FILE%/*}"
cat > "$ENV_FILE.new" <<EOF
PUBLIC_URL=https://$DOMAIN
BIND=127.0.0.1:8110
DATABASE_PATH=/var/lib/guildwright/guildwright.db
DISCORD_CLIENT_ID=$ID
DISCORD_CLIENT_SECRET=$SECRET
DISCORD_PUBLIC_KEY=$KEY
DISCORD_BOT_TOKEN=$TOKEN
CONTACT=$(old CONTACT)
EOF
mv "$ENV_FILE.new" "$ENV_FILE"
echo "Saved to $ENV_FILE (only root can read it)."

if [[ ! -e $LINK ]]; then
  getent ahosts "$DOMAIN" >/dev/null ||
    fail "$DOMAIN has no DNS record yet. Add it, wait a minute and run this again. Your token is saved."
  echo "Adding the website and its HTTPS certificate..."
  (umask 022; sed "s/DOMAIN/$DOMAIN/" /opt/guildwright/nginx.conf > "$SITE")
  ln -s "$SITE" "$LINK"
  if ! nginx -t 2>&1; then rm "$LINK"; fail "nginx refused the new site, so it was removed. Other sites are unaffected."; fi
  systemctl reload nginx
  if ! certbot --nginx --non-interactive --redirect -d "$DOMAIN"; then
    rm "$LINK"; nginx -t && systemctl reload nginx
    fail "No certificate was issued, so the site was removed again. Check that the DNS record points to this server."
  fi
elif ! grep -q "server_name $DOMAIN;" "$SITE"; then
  fail "The website is already set up for another domain. See $SITE."
fi

echo "Starting Guildwright..."
systemctl enable --quiet guildwright
systemctl restart guildwright
for _ in {1..20}; do
  sleep 1
  curl -fsS --max-time 3 -o /dev/null http://127.0.0.1:8110/health 2>/dev/null && ready=1 && break
done
[[ ${ready:-} ]] || fail "It did not start. See why with: sudo journalctl -u guildwright -n 30"

cat <<EOF

Guildwright is running.

Finish in the Developer Portal (https://discord.com/developers/applications/$ID):
  1. OAuth2 > Redirects, add:
       https://$DOMAIN/oauth/discord/callback
  2. General Information > Interactions Endpoint URL:
       https://$DOMAIN/discord/interactions

Add the bot to your server:
  https://discord.com/oauth2/authorize?client_id=$ID&scope=bot+applications.commands&permissions=8866461766385655

Connect your AI app to:
  https://$DOMAIN/mcp
EOF
if [[ $PUBLIC == True ]]; then
  echo
  echo "NOTE: 'Public Bot' is on, so anyone can add this bot. Turn it off under Bot until you are ready for that."
fi
