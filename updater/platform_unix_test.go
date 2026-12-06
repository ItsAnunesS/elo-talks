//go:build !windows

package main

import (
	"os"
	"path/filepath"
	"testing"
)

func assertPrivateProgress(t *testing.T, path string) {
	t.Helper()
	info, err := os.Stat(path)
	if err != nil || info.Mode().Perm() != 0600 {
		t.Fatal("Progress must be private", err)
	}
}

func TestAtomicReplacementPreservesPreviousImage(t *testing.T) {
	dir := t.TempDir()
	target := filepath.Join(dir, "Elo Talks.AppImage")
	stage := filepath.Join(dir, "stage")
	os.Mkdir(stage, 0700)
	image := filepath.Join(stage, "new.AppImage")
	os.WriteFile(target, []byte("old verified image"), 0755)
	os.WriteFile(image, []byte("new verified image"), 0600)
	if err := replaceImage(image, target, stage); err != nil {
		t.Fatal(err)
	}
	current, _ := os.ReadFile(target)
	previous, _ := os.ReadFile(filepath.Join(stage, "previous.AppImage"))
	if string(current) != "new verified image" || string(previous) != "old verified image" {
		t.Fatal("replacement lost an image")
	}
	info, _ := os.Stat(target)
	if info.Mode().Perm() != 0755 {
		t.Fatal("image is not executable")
	}
}
func TestReplacementFailurePreservesTarget(t *testing.T) {
	dir := t.TempDir()
	target := filepath.Join(dir, "current")
	image := filepath.Join(dir, "new")
	os.WriteFile(target, []byte("old"), 0755)
	os.WriteFile(image, []byte("new"), 0600)
	// Existing backup prevents the transaction from overwriting previous recovery data.
	os.WriteFile(filepath.Join(dir, "previous.AppImage"), []byte("backup"), 0600)
	if replaceImage(image, target, dir) == nil {
		t.Fatal("overwrote recovery data")
	}
	current, _ := os.ReadFile(target)
	if string(current) != "old" {
		t.Fatal("changed current image after failure")
	}
}
