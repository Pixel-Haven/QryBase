// Command qrybase-cloud is the single-binary Go + PostgreSQL 18 backend powering
// both PixelHaven Managed QryBase Cloud (PROFILE=saas) and air-gappable
// self-hosted deployments (PROFILE=selfhosted).
package main

import (
	"fmt"
	"os"

	"github.com/pixelhaven/qrybase/cloud/internal/version"
)

func main() {
	if len(os.Args) < 2 {
		printUsage()
		os.Exit(2)
	}

	switch os.Args[1] {
	case "version":
		fmt.Printf("qrybase-cloud %s\n", version.Version)
	case "serve", "migrate", "bootstrap", "healthcheck":
		fmt.Fprintf(os.Stderr, "qrybase-cloud %s: command %q scaffolded in M0; full runtime lands in M1\n", version.Version, os.Args[1])
		os.Exit(1)
	case "-h", "--help", "help":
		printUsage()
	default:
		fmt.Fprintf(os.Stderr, "unknown command %q\n\n", os.Args[1])
		printUsage()
		os.Exit(2)
	}
}

func printUsage() {
	fmt.Println("Usage: qrybase-cloud <command>")
	fmt.Println()
	fmt.Println("Commands:")
	fmt.Println("  serve         Start the HTTP API server (PROFILE=saas|selfhosted)")
	fmt.Println("  migrate       Run forward-only PostgreSQL 18 schema migrations")
	fmt.Println("  bootstrap     Issue a one-time self-hosted owner claim code")
	fmt.Println("  healthcheck   Probe local /healthz for shell-less OCI containers")
	fmt.Println("  version       Print binary version")
}
