//go:build windows

package main

import (
	"golang.org/x/sys/windows"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func assertPrivateProgress(t *testing.T, path string) {
	t.Helper()
	descriptor, err := windows.GetNamedSecurityInfo(path, windows.SE_FILE_OBJECT, windows.DACL_SECURITY_INFORMATION)
	if err != nil {
		t.Fatal(err)
	}
	user, err := windows.GetCurrentProcessToken().GetTokenUser()
	if err != nil {
		t.Fatal(err)
	}
	// SDDL can encode the current SID with a well-known alias, such as LA.
	userAccess, err := windows.SecurityDescriptorFromString("D:(A;;FA;;;" + user.User.Sid.String() + ")")
	if err != nil {
		t.Fatal(err)
	}
	expectedUser := strings.TrimPrefix(userAccess.String(), "D:")
	control, _, err := descriptor.Control()
	access := descriptor.String()
	if err != nil || control&windows.SE_DACL_PROTECTED == 0 || strings.Count(access, "(") != 2 || !strings.Contains(access, expectedUser) || !strings.Contains(access, "(A;;FA;;;SY)") {
		t.Fatal("Progress must allow only this user and System", access, err)
	}
}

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
