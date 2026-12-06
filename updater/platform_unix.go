//go:build !windows

package main

import (
	"os"
	"path/filepath"
	"strings"
)

func imageName(v string) string                          { return "Elo.Talks_" + strings.TrimPrefix(v, "v") + "_amd64.AppImage" }
func trustedStage(info os.FileInfo) bool                 { return info.IsDir() && info.Mode().Perm() == 0700 }
func installVerified(image, target, dir, _ string) error { return replaceImage(image, target, dir) }
func replaceImage(image, target, dir string) error {
	if e := os.Chmod(image, 0755); e != nil {
		return e
	}
	// Preserve the old inode, then atomically replace the launcher target.
	backup := filepath.Join(dir, "previous.AppImage")
	if e := os.Link(target, backup); e != nil {
		return e
	}
	if e := os.Rename(image, target); e != nil {
		_ = os.Remove(backup)
		return e
	}
	// Once rename succeeds the new, fully verified executable is installed.
	// A directory fsync failure must not misreport that the old image is installed.
	if parent, err := os.Open(filepath.Dir(target)); err == nil {
		_ = parent.Sync()
		_ = parent.Close()
	}
	return nil
}

func stageImageName() string { return "new.AppImage" }

func protectProgressFile(path string) error { return os.Chmod(path, 0600) }
