package main

import "testing"

func TestParseDevice(t *testing.T) {
	for _, want := range []string{"cpu", "cuda", "rocm"} {
		if got, err := parseDevice(want); err != nil || got != want {
			t.Fatalf("parseDevice(%q) = %q, %v", want, got, err)
		}
	}
	if _, err := parseDevice("metal"); err == nil {
		t.Fatal("unsupported device should fail")
	}
}

func TestDeviceNoticeDoesNotClaimAMDWindowsTrainingSupport(t *testing.T) {
	if got := deviceNotice("rocm", "windows"); got == "" || !containsFold(got, "belum didukung") {
		t.Fatalf("unexpected AMD/Windows notice: %q", got)
	}
}
