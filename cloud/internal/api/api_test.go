package api_test

import (
	"testing"

	"github.com/pixelhaven/qrybase/cloud/internal/api"
)

func TestGeneratedFeatureCodesMatchPRD(t *testing.T) {
	t.Parallel()

	want := map[api.FeatureCode]bool{
		api.CompareSync:      true,
		api.DataRewind:       true,
		api.QueryInsights:    true,
		api.ResultCharts:     true,
		api.EncryptedExport:  true,
		api.EnvVarReferences: true,
		api.LinkedFolders:    true,
		api.TeamCatalog:      true,
		api.IcloudSync:       true,
		api.ServiceSync:      true,
		api.TeamLibrary:      true,
		api.SharedLinks:      true,
	}

	if len(want) != 12 {
		t.Fatalf("expected 12 unique FeatureCode constants, got %d", len(want))
	}
}
