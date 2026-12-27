// Cloudflare Pages Advanced Mode Worker (_worker.js)
// Routes QryBase's dedicated production subdomains (account.qrybase.dev, docs.qrybase.dev,
// share.qrybase.dev, qrybase.dev, www.qrybase.dev) cleanly onto one unified Pages deployment.
export default {
  async fetch(request, env) {
    const url = new URL(request.url);
    const host = url.hostname.toLowerCase();
    const path = url.pathname;

    // Serve release manifests from Git and redirect release binaries directly to GitHub Releases
    // (must run before env.ASSETS.fetch so Cloudflare Pages SPA index.html fallback cannot intercept missing binaries).
    if (path.startsWith("/downloads/")) {
      const filename = path.slice("/downloads/".length);
      const match = filename.match(/^[A-Za-z0-9._-]+-(\d+\.\d+\.\d+)-[A-Za-z0-9._-]+\.(dmg|zip|tar\.gz|msix|exe|deb|rpm|AppImage)(\.asc)?$/);
      if (match) {
        const tag = `v${match[1]}`;
        return Response.redirect(
          `https://github.com/Pixel-Haven/QryBase/releases/download/${tag}/${encodeURIComponent(filename)}`,
          302
        );
      }
      return env.ASSETS.fetch(request);
    }

    // Never rewrite static assets, OpenPGP keys, well-known verification files, or machine-readable agent docs.
    if (
      path === "/styles.css" ||
      path === "/portal.css" ||
      path === "/boot.js" ||
      path === "/site.js" ||
      path === "/portal.js" ||
      path === "/share.js" ||
      path === "/llms.txt" ||
      path === "/llms-full.txt" ||
      path === "/robots.txt" ||
      path === "/gpg.asc" ||
      path.startsWith("/.well-known/") ||
      path.endsWith(".asc") ||
      path.endsWith(".svg") ||
      path.endsWith(".png") ||
      path.endsWith(".ico") ||
      path.endsWith(".json") ||
      path.endsWith(".txt")
    ) {
      return env.ASSETS.fetch(request);
    }

    // 1. Account & Team Portal (https://account.qrybase.dev)
    if (host === "account.qrybase.dev") {
      if (path === "/" || path === "/portal" || path === "/portal.html" || path === "/callback" || path === "/oauth/callback") {
        return env.ASSETS.fetch(new URL("/portal", url.origin));
      }
      if (path === "/docs" || path === "/docs.html") {
        return Response.redirect("https://docs.qrybase.dev/", 302);
      }
      if (path === "/share" || path === "/share.html" || path.startsWith("/s/")) {
        return Response.redirect(`https://share.qrybase.dev${path}${url.search}`, 302);
      }
      if (path === "/agents" || path === "/agents.html") {
        return Response.redirect("https://qrybase.dev/agents", 302);
      }
      if (path === "/pricing" || path === "/pricing.html") {
        return Response.redirect("https://qrybase.dev/pricing", 302);
      }
      if (path === "/donate" || path === "/donate.html") {
        return Response.redirect(`https://qrybase.dev/donate${url.search}`, 302);
      }
      if (path === "/privacy" || path === "/privacy.html") {
        return Response.redirect("https://qrybase.dev/privacy", 302);
      }
      if (path === "/terms" || path === "/terms.html") {
        return Response.redirect("https://qrybase.dev/terms", 302);
      }
      if (path === "/index.html") {
        return Response.redirect("https://qrybase.dev/", 302);
      }
      return env.ASSETS.fetch(request);
    }

    // 2. Documentation (https://docs.qrybase.dev)
    if (host === "docs.qrybase.dev") {
      if (path === "/" || path === "/docs" || path === "/docs.html") {
        return env.ASSETS.fetch(new URL("/docs", url.origin));
      }
      if (path === "/portal" || path === "/portal.html") {
        return Response.redirect(`https://account.qrybase.dev/${url.search}`, 302);
      }
      if (path === "/share" || path === "/share.html" || path.startsWith("/s/")) {
        return Response.redirect(`https://share.qrybase.dev${path}${url.search}`, 302);
      }
      if (path === "/agents" || path === "/agents.html") {
        return Response.redirect("https://qrybase.dev/agents", 302);
      }
      if (path === "/pricing" || path === "/pricing.html") {
        return Response.redirect("https://qrybase.dev/pricing", 302);
      }
      if (path === "/donate" || path === "/donate.html") {
        return Response.redirect(`https://qrybase.dev/donate${url.search}`, 302);
      }
      if (path === "/privacy" || path === "/privacy.html") {
        return Response.redirect("https://qrybase.dev/privacy", 302);
      }
      if (path === "/terms" || path === "/terms.html") {
        return Response.redirect("https://qrybase.dev/terms", 302);
      }
      if (path === "/index.html") {
        return Response.redirect("https://qrybase.dev/", 302);
      }
      return env.ASSETS.fetch(request);
    }

    // 3. Read-Only Share Viewer (https://share.qrybase.dev & https://share.qrybase.dev/s/<token>)
    if (host === "share.qrybase.dev") {
      if (path === "/" || path === "/share" || path === "/share.html" || path.startsWith("/s/")) {
        return env.ASSETS.fetch(new URL("/share", url.origin));
      }
      if (path === "/portal" || path === "/portal.html") {
        return Response.redirect(`https://account.qrybase.dev/${url.search}`, 302);
      }
      if (path === "/docs" || path === "/docs.html") {
        return Response.redirect("https://docs.qrybase.dev/", 302);
      }
      if (path === "/agents" || path === "/agents.html") {
        return Response.redirect("https://qrybase.dev/agents", 302);
      }
      if (path === "/pricing" || path === "/pricing.html") {
        return Response.redirect("https://qrybase.dev/pricing", 302);
      }
      if (path === "/donate" || path === "/donate.html") {
        return Response.redirect(`https://qrybase.dev/donate${url.search}`, 302);
      }
      if (path === "/privacy" || path === "/privacy.html") {
        return Response.redirect("https://qrybase.dev/privacy", 302);
      }
      if (path === "/terms" || path === "/terms.html") {
        return Response.redirect("https://qrybase.dev/terms", 302);
      }
      if (path === "/index.html") {
        return Response.redirect("https://qrybase.dev/", 302);
      }
      return env.ASSETS.fetch(request);
    }

    // 4. Primary site (https://qrybase.dev & https://www.qrybase.dev)
    if (host === "qrybase.dev" || host === "www.qrybase.dev") {
      if (path === "/portal" || path === "/portal.html") {
        return Response.redirect(`https://account.qrybase.dev/${url.search}`, 302);
      }
      if (path === "/docs" || path === "/docs.html") {
        return Response.redirect(`https://docs.qrybase.dev/${url.search}`, 302);
      }
      if (path === "/share" || path === "/share.html" || path.startsWith("/s/")) {
        const targetPath = (path === "/share" || path === "/share.html") ? "/" : path;
        return Response.redirect(`https://share.qrybase.dev${targetPath}${url.search}`, 302);
      }
    }

    return env.ASSETS.fetch(request);
  },
};
