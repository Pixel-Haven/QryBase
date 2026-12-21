package billing

import (
	"strings"
	"testing"
)

func TestComputeAdjustmentAmounts(t *testing.T) {
	// 100% comp Team annual 10 seats ($120/seat/yr = $1,200 subtotal, $1,200 discount, $0 net)
	sub, disc, total, pct := ComputeAdjustmentAmounts("team", "annual", 10, "USD", 15.42, "comp", 0, nil)
	if sub <= 0 {
		t.Fatalf("expected positive subtotal for team annual 10 seats, got %d", sub)
	}
	if disc != sub {
		t.Fatalf("expected comp discount %d to equal subtotal %d", disc, sub)
	}
	if total != 0 {
		t.Fatalf("expected comp total 0, got %d", total)
	}
	if pct != 100 {
		t.Fatalf("expected comp effective percent 100, got %v", pct)
	}

	// 50% discount on Pro monthly
	sub, disc, total, pct = ComputeAdjustmentAmounts("pro", "monthly", 1, "USD", 15.42, "percent", 50, nil)
	if sub <= 0 || total != sub-disc || pct != 50 {
		t.Fatalf("unexpected 50%% discount math: sub=%d disc=%d total=%d pct=%v", sub, disc, total, pct)
	}

	// Fixed custom negotiated price ($10.00 = 1000 cents) on Team annual 5 seats
	fixed := int64(1000)
	sub, disc, total, pct = ComputeAdjustmentAmounts("team", "annual", 5, "USD", 15.42, "fixed", 0, &fixed)
	if total != 1000 || disc != sub-1000 || pct <= 0 || pct >= 100 {
		t.Fatalf("unexpected fixed discount math: sub=%d disc=%d total=%d pct=%v", sub, disc, total, pct)
	}

	// Free plan always zero
	sub, disc, total, pct = ComputeAdjustmentAmounts("free", "monthly", 1, "USD", 15.42, "comp", 100, nil)
	if sub != 0 || disc != 0 || total != 0 || pct != 0 {
		t.Fatalf("expected free plan 0/0/0/0, got %d/%d/%d/%v", sub, disc, total, pct)
	}
}

func TestFormatDiscountLabel(t *testing.T) {
	lbl := formatDiscountLabel("comp", 100, "Founding Creator — Pixel Haven")
	if !strings.Contains(lbl, "Founding Creator") || !strings.Contains(lbl, "100% Comp") {
		t.Fatalf("unexpected comp label: %q", lbl)
	}
	lblPct := formatDiscountLabel("percent", 40, "Academic Grant")
	if !strings.Contains(lblPct, "Academic Grant") || !strings.Contains(lblPct, "40% off") {
		t.Fatalf("unexpected percent label: %q", lblPct)
	}
	lblFixed := formatDiscountLabel("fixed", 0, "Partner Rate")
	if !strings.Contains(lblFixed, "Partner Rate") || !strings.Contains(lblFixed, "Custom Negotiated Rate") {
		t.Fatalf("unexpected fixed label: %q", lblFixed)
	}
}
