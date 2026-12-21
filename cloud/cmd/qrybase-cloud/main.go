// Command qrybase-cloud is the single-binary Go + PostgreSQL 18 backend powering
// both PixelHaven Managed QryBase Cloud (PROFILE=saas) and air-gappable
// self-hosted deployments (PROFILE=selfhosted).
package main

import (
	"context"
	"errors"
	"fmt"
	"log/slog"
	"net"
	"net/http"
	"os"
	"os/signal"
	"strings"
	"syscall"
	"time"

	"github.com/jackc/pgx/v5/pgxpool"

	"github.com/pixelhaven/qrybase/cloud/internal/audit"
	"github.com/pixelhaven/qrybase/cloud/internal/config"
	qbcrypto "github.com/pixelhaven/qrybase/cloud/internal/crypto"
	"github.com/pixelhaven/qrybase/cloud/internal/httpapi"
	"github.com/pixelhaven/qrybase/cloud/internal/identity"
	"github.com/pixelhaven/qrybase/cloud/internal/version"
	"github.com/pixelhaven/qrybase/cloud/migrations"
)

func main() {
	if len(os.Args) < 2 {
		printUsage()
		os.Exit(2)
	}

	logger := slog.New(slog.NewJSONHandler(os.Stdout, &slog.HandlerOptions{Level: slog.LevelInfo}))

	var err error
	switch os.Args[1] {
	case "version":
		fmt.Printf("qrybase-cloud %s\n", version.Version)
		return
	case "healthcheck":
		err = runHealthcheck()
	case "migrate":
		if len(os.Args) < 3 || os.Args[2] != "up" {
			err = errors.New("usage: qrybase-cloud migrate up")
		} else {
			err = runMigrateUp(logger)
		}
	case "bootstrap":
		err = runBootstrap(logger)
	case "serve":
		err = runServe(logger)
	case "-h", "--help", "help":
		printUsage()
		return
	default:
		fmt.Fprintf(os.Stderr, "unknown command %q\n\n", os.Args[1])
		printUsage()
		os.Exit(2)
	}

	if err != nil {
		logger.Error("command_failed", "command", os.Args[1], "error", err.Error())
		os.Exit(1)
	}
}

func runServe(logger *slog.Logger) error {
	cfg, err := config.LoadFromEnv()
	if err != nil {
		return fmt.Errorf("config validation failed: %w", err)
	}
	defer qbcrypto.ZeroBytes(cfg.SigningPrivateKey)

	ctx, stop := signal.NotifyContext(context.Background(), syscall.SIGINT, syscall.SIGTERM)
	defer stop()

	pool, err := pgxpool.New(ctx, cfg.DatabaseURL)
	if err != nil {
		return fmt.Errorf("connect PostgreSQL: %w", err)
	}
	defer pool.Close()

	pingCtx, pingCancel := context.WithTimeout(ctx, 10*time.Second)
	defer pingCancel()
	if err := pool.Ping(pingCtx); err != nil {
		return fmt.Errorf("ping PostgreSQL: %w", err)
	}

	if applied, err := migrations.Up(ctx, pool); err != nil {
		return fmt.Errorf("apply startup migrations: %w", err)
	} else if applied > 0 {
		logger.Info("startup_migrations_applied", "applied", applied)
	}

	srv, err := httpapi.NewServer(cfg, pool, logger)
	if err != nil {
		return fmt.Errorf("init server: %w", err)
	}

	if cfg.Profile == config.ProfileSaas {
		if err := srv.Adjustments().SeedCreatorAdjustments(ctx); err != nil {
			logger.Warn("creator_adjustments_seed_warning", "error", err.Error())
		}
	}

	httpServer := &http.Server{
		Addr:              cfg.ListenAddr,
		Handler:           srv.Handler(),
		ReadHeaderTimeout: 10 * time.Second,
		ReadTimeout:       30 * time.Second,
		WriteTimeout:      60 * time.Second,
		IdleTimeout:       120 * time.Second,
	}

	errCh := make(chan error, 1)
	go func() {
		logger.Info("qrybase_cloud_started",
			"version", version.Version,
			"profile", cfg.Profile,
			"listen_addr", cfg.ListenAddr,
			"public_api_origin", cfg.PublicAPIOrigin,
			"billing_enabled", cfg.BillingEnabled(),
			"mail_driver", cfg.MailDriver,
			"mail_from", cfg.MailFromAddress,
		)
		if listenErr := httpServer.ListenAndServe(); listenErr != nil && !errors.Is(listenErr, http.ErrServerClosed) {
			errCh <- listenErr
		}
		close(errCh)
	}()

	select {
	case <-ctx.Done():
		logger.Info("qrybase_cloud_shutting_down")
		shutdownCtx, cancel := context.WithTimeout(context.Background(), 15*time.Second)
		defer cancel()
		return httpServer.Shutdown(shutdownCtx)
	case listenErr := <-errCh:
		return listenErr
	}
}

func runMigrateUp(logger *slog.Logger) error {
	dbURL := strings.TrimSpace(os.Getenv("DATABASE_URL"))
	if dbURL == "" {
		return errors.New("DATABASE_URL is required")
	}
	ctx, cancel := context.WithTimeout(context.Background(), 60*time.Second)
	defer cancel()

	pool, err := pgxpool.New(ctx, dbURL)
	if err != nil {
		return fmt.Errorf("connect PostgreSQL: %w", err)
	}
	defer pool.Close()

	applied, err := migrations.Up(ctx, pool)
	if err != nil {
		return err
	}
	logger.Info("migrations_complete", "applied", applied)
	return nil
}

func runBootstrap(logger *slog.Logger) error {
	cfg, err := config.LoadFromEnv()
	if err != nil {
		return err
	}
	defer qbcrypto.ZeroBytes(cfg.SigningPrivateKey)
	if cfg.Profile != config.ProfileSelfhosted {
		return errors.New("bootstrap is only supported when PROFILE=selfhosted")
	}
	ctx, cancel := context.WithTimeout(context.Background(), 30*time.Second)
	defer cancel()

	pool, err := pgxpool.New(ctx, cfg.DatabaseURL)
	if err != nil {
		return err
	}
	defer pool.Close()

	idSvc := identity.New(pool, cfg, audit.New(pool, logger))
	code, expiresAt, err := idSvc.CreateBootstrapClaim(ctx, 30*time.Minute)
	if err != nil {
		return err
	}
	logger.Info("bootstrap_claim_issued", "expires_at", expiresAt.Format(time.RFC3339))
	fmt.Printf("One-time owner bootstrap claim code (valid until %s):\n%s\n", expiresAt.Format(time.RFC3339), code)
	return nil
}

func runHealthcheck() error {
	addr := strings.TrimSpace(os.Getenv("LISTEN_ADDR"))
	if addr == "" {
		addr = ":8080"
	}
	host, port, err := net.SplitHostPort(addr)
	if err != nil {
		return fmt.Errorf("invalid LISTEN_ADDR %q: %w", addr, err)
	}
	switch host {
	case "", "0.0.0.0":
		host = "127.0.0.1"
	case "::":
		host = "::1"
	}

	ctx, cancel := context.WithTimeout(context.Background(), 3*time.Second)
	defer cancel()

	req, err := http.NewRequestWithContext(ctx, http.MethodGet, fmt.Sprintf("http://%s/healthz", net.JoinHostPort(host, port)), nil) //nolint:gosec // local container healthcheck always targets loopback
	if err != nil {
		return err
	}
	client := &http.Client{
		Timeout: 3 * time.Second,
		Transport: &http.Transport{
			Proxy: nil,
		},
	}
	resp, err := client.Do(req) //nolint:gosec // local container healthcheck always targets loopback
	if err != nil {
		return err
	}
	defer func() { _ = resp.Body.Close() }()
	if resp.StatusCode != http.StatusOK {
		return fmt.Errorf("healthcheck returned status %d", resp.StatusCode)
	}
	return nil
}

func printUsage() {
	fmt.Println("Usage: qrybase-cloud <command>")
	fmt.Println()
	fmt.Println("Commands:")
	fmt.Println("  serve         Start the HTTP API server (PROFILE=saas|selfhosted)")
	fmt.Println("  migrate up    Run forward-only PostgreSQL 18 schema migrations")
	fmt.Println("  bootstrap     Issue a one-time self-hosted owner claim code")
	fmt.Println("  healthcheck   Probe local /healthz for shell-less OCI containers")
	fmt.Println("  version       Print binary version")
}
