//go:build windows

package main

import (
	"errors"
	"golang.org/x/sys/windows"
	"os"
	"os/exec"
	"path/filepath"
	"strconv"
	"strings"
)

func imageName(v string) string          { return "Elo.Talks_" + strings.TrimPrefix(v, "v") + "_x64.msi" }
func trustedStage(info os.FileInfo) bool { return info.IsDir() && info.Mode()&os.ModeSymlink == 0 }
func installVerified(image, target, dir, version string) error {
	// Signature and complete installer hash were reverified by install() before this point.
	raw := os.Getenv("ELO_UPDATE_PARENT_PID")
	pid, err := strconv.ParseUint(raw, 10, 32)
	if err != nil || pid == 0 {
		return errors.New("trusted application process is required")
	}
	parent, err := windows.OpenProcess(windows.SYNCHRONIZE|windows.PROCESS_QUERY_LIMITED_INFORMATION, false, uint32(pid))
	if err == nil {
		defer windows.CloseHandle(parent)
		var name [32768]uint16
		length := uint32(len(name))
		if windows.QueryFullProcessImageName(parent, 0, &name[0], &length) != nil || !strings.EqualFold(filepath.Clean(windows.UTF16ToString(name[:length])), filepath.Clean(target)) {
			return errors.New("untrusted application process")
		}
		state, err := windows.WaitForSingleObject(parent, 120000)
		if err != nil || state != windows.WAIT_OBJECT_0 {
			return errors.New("close Elo Talks before installing the verified update")
		}
	} else if !errors.Is(err, windows.ERROR_INVALID_PARAMETER) {
		return errors.New("could not verify application closure")
	}
	system, err := windows.GetSystemDirectory()
	if err != nil {
		return err
	}
	command := exec.Command(filepath.Join(system, "msiexec.exe"), "/i", image, "/qb!", "/norestart")
	if err = command.Run(); err != nil {
		var status *exec.ExitError
		if !errors.As(err, &status) || status.ExitCode() != 3010 {
			return errors.New("Windows Installer could not complete the update; reopen Elo Talks and try again")
		}
	}
	next := exec.Command(target)
	next.Env = append(os.Environ(), "ELO_EXPECTED_UPDATE_VERSION="+version)
	next.Dir = filepath.Dir(target)
	if err = next.Start(); err != nil {
		return errors.New("update installed; reopen Elo Talks from the Start menu")
	}
	return nil
}

// Retained only for the existing negative installation tests. AppImages are never replaced on Windows.
func replaceImage(_, _, _ string) error {
	return errors.New("Windows updates require a verified MSI installer")
}

func stageImageName() string { return "new.msi" }

func protectProgressFile(path string) error {
	user, err := windows.GetCurrentProcessToken().GetTokenUser()
	if err != nil {
		return err
	}
	descriptor, err := windows.SecurityDescriptorFromString("D:P(A;;FA;;;" + user.User.Sid.String() + ")(A;;FA;;;SY)")
	if err != nil {
		return err
	}
	acl, _, err := descriptor.DACL()
	if err != nil {
		return err
	}
	return windows.SetNamedSecurityInfo(path, windows.SE_FILE_OBJECT, windows.DACL_SECURITY_INFORMATION|windows.PROTECTED_DACL_SECURITY_INFORMATION, nil, nil, acl, nil)
}
