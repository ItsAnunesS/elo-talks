package main

import (
	"errors"
	"net/url"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func TestVersionOrder(t *testing.T) {
	for _, pair := range [][2]string{{"0.1.20", "0.1.9"}, {"v1.0.0", "0.99.99"}} {
		if !newer(pair[0], pair[1]) {
			t.Fatal(pair)
		}
	}
	for _, candidate := range []string{"0.1.9", "0.1.8", "0.1.10-beta", "0.01.11", "../0.1.12", "0.1.+12"} {
		if newer(candidate, "0.1.9") {
			t.Fatal(candidate)
		}
	}
}
func TestReleaseAssetOrigin(t *testing.T) {
	for _, address := range []string{"http://github.com/a", "https://github.com.evil.test/a", "https://user@github.com/a", "https://github.com:8443/a"} {
		u, _ := url.Parse(address)
		if downloadHost(u) {
			t.Fatal(address)
		}
	}
	r := Release{Tag: "v0.1.20", Assets: []Asset{{Name: "image", URL: repository + "/releases/download/v0.1.19/image"}}}
	if _, err := asset(&r, "image"); err == nil {
		t.Fatal("accepted another release")
	}
}
func TestManifestBinding(t *testing.T) {
	hash := strings.Repeat("a", 64)
	line := hash + "  " + strings.Replace(imageName("0.1.20"), "Elo.Talks_", "Elo Talks_", 1) + "\n"
	if got, err := digest([]byte(line), imageName("v0.1.20")); err != nil || got != hash {
		t.Fatal(got, err)
	}
	for _, data := range []string{line + line, "bad  " + imageName("0.1.20"), line} {
		name := imageName("0.1.20")
		if data == line {
			name = imageName("0.1.21")
		}
		if _, err := digest([]byte(data), name); err == nil {
			t.Fatal("accepted invalid manifest")
		}
	}
}
func TestRejectTamperingAndSymlinks(t *testing.T) {
	dir := t.TempDir()
	image := filepath.Join(dir, "image")
	os.WriteFile(image, []byte("tampered"), 0600)
	if imageHash(image, strings.Repeat("0", 64)) == nil {
		t.Fatal("accepted tampering")
	}
	link := filepath.Join(dir, "link")
	if err := os.Symlink(image, link); err != nil {
		t.Fatal(err)
	}
	if regular(link) == nil {
		t.Fatal("accepted symlink")
	}
	if authenticate(dir) == nil {
		t.Fatal("accepted unsigned update")
	}
	if install("0.1.1", image, dir) == nil {
		t.Fatal("accepted untrusted staging")
	}
}

func TestUntrustedSignatureCannotReplaceInstalledImage(t *testing.T) {
	dir := t.TempDir()
	target := filepath.Join(dir, "current.AppImage")
	os.WriteFile(target, []byte("installed"), 0755)
	stage, err := os.MkdirTemp(dir, ".elo-update-")
	if err != nil {
		t.Fatal(err)
	}
	os.WriteFile(filepath.Join(stage, "release.json"), []byte(`{"version":"0.1.99","asset":"`+imageName("0.1.99")+`"}`), 0600)
	os.WriteFile(filepath.Join(stage, stageImageName()), []byte("attacker"), 0600)
	os.WriteFile(filepath.Join(stage, "SHA256SUMS"), []byte(strings.Repeat("0", 64)+"  "+imageName("0.1.99")+"\n"), 0600)
	os.WriteFile(filepath.Join(stage, "SHA256SUMS.sigstore.json"), []byte(`{}`), 0600)
	if err := install("0.1.1", target, stage); !errors.Is(err, errSignature) {
		t.Fatal("expected rejection at signature verification", err)
	}
	current, _ := os.ReadFile(target)
	if string(current) != "installed" {
		t.Fatal("signature failure changed executable")
	}
}

func TestPublishedReleaseSignature(t *testing.T) {
	if os.Getenv("ELO_UPDATER_NETWORK_TEST") != "1" {
		t.Skip("requires Sigstore TUF network access")
	}
	if err := authenticate("testdata/release"); err != nil {
		t.Fatal(err)
	}
	dir := t.TempDir()
	signature, err := os.ReadFile("testdata/release/SHA256SUMS.sigstore.json")
	if err != nil {
		t.Fatal(err)
	}
	os.WriteFile(filepath.Join(dir, "SHA256SUMS.sigstore.json"), signature, 0600)
	os.WriteFile(filepath.Join(dir, "SHA256SUMS"), []byte("modified manifest"), 0600)
	if authenticate(dir) == nil {
		t.Fatal("accepted modified signed manifest")
	}
}
