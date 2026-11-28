# Installing FireCanvas on Windows

Releases are signed with FireCanvas's own publisher certificate
(`firecanvas-publisher.cer`, attached to every release). It is self-signed, so
Windows does not know it until you add it.

- Subject: `CN=7F0CBC95-8035-4AF2-9B17-C38D58351CE5` (publisher "K3D0")
- Code signing only, not a certificate authority
- SHA-256 fingerprint:
  `44:76:33:B9:14:49:74:0C:1A:1E:DF:81:1A:D9:91:6E:35:18:22:0A:75:F9:4B:0D:AA:EB:34:E1:88:3A:28:BC`
- Valid until 2031-11-27

**Only add it if you trust this publisher.** Check the fingerprint first:

```powershell
certutil -hashfile firecanvas-publisher.cer SHA256
```

## MSIX

In an **administrator** PowerShell:

```powershell
Import-Certificate -FilePath .\firecanvas-publisher.cer -CertStoreLocation Cert:\LocalMachine\TrustedPeople
Add-AppxPackage .\FireCanvas_<version>_x64.msix
```

## MSI or setup .exe

These install without the certificate (SmartScreen warns about an unknown
publisher). To have Windows show the publisher as verified, also import it as
administrator into the root and publisher stores:

```powershell
Import-Certificate -FilePath .\firecanvas-publisher.cer -CertStoreLocation Cert:\LocalMachine\Root
Import-Certificate -FilePath .\firecanvas-publisher.cer -CertStoreLocation Cert:\LocalMachine\TrustedPublisher
```

## Removing the trust

```powershell
Get-ChildItem Cert:\LocalMachine -Recurse |
  Where-Object Subject -eq 'CN=7F0CBC95-8035-4AF2-9B17-C38D58351CE5' | Remove-Item
```

FireCanvas needs the Microsoft Edge WebView2 runtime (included in Windows 11).
