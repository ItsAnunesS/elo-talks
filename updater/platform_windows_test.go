//go:build windows

package main

import (
	"os"
	"path/filepath"
	"testing"
)

func TestWindowsUpdateSelectsOnlyTheMSIAndNeverReplacesRunningFiles(t *testing.T) {
	if imageName("v0.5.42") != "Elo.Talks_0.5.42_x64.msi" || stageImageName() != "new.msi" {
		t.Fatal("incorrect Windows artifact selection")
	}
	dir := t.TempDir()
	target := filepath.Join(dir, "elo-talks.exe")
	image := filepath.Join(dir, "new.msi")
	os.WriteFile(target, []byte("current application"), 0600)
	os.WriteFile(image, []byte("unverified package"), 0600)
	t.Setenv("ELO_UPDATE_PARENT_PID", "")
	if installVerified(image, target, dir, "0.5.42") == nil {
		t.Fatal("accepted installation without a trusted parent process")
	}
	if replaceImage(image, target, dir) == nil {
		t.Fatal("replaced a Windows executable as an AppImage")
	}
	bytes, _ := os.ReadFile(target)
	if string(bytes) != "current application" {
		t.Fatal("modified the installed application")
	}
}
