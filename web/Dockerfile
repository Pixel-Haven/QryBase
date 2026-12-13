# QryBase Web & Release Downloads Container (by PixelHaven)
# Serves qrybase.dev marketing site, Account Portal, Read-Only Share Viewer,
# Docs, and SHA-256 verified binary downloads from /downloads/*.
FROM caddy:2-alpine

COPY Caddyfile /etc/caddy/Caddyfile
COPY index.html docs.html portal.html share.html styles.css site.js portal.js share.js /srv/www/
COPY downloads/ /srv/www/downloads/

EXPOSE 8080

HEALTHCHECK --interval=15s --timeout=3s --start-period=3s --retries=3 \
  CMD wget -qO- http://127.0.0.1:8080/healthz >/dev/null || exit 1
