# ClamAV scan (native-clamav-scan)

A scan package (scan-v1): before Kyubi parses a file from outside (a workbook or mapping file to
import), the file is held in quarantine and handed to the ClamAV daemon on this computer
(`clamd`, INSTREAM). Clean: the file is read. Found something: it is never read and stays in
`quarantine/flagged`. No answer (clamd not running, too slow): it waits in `quarantine/held`.

Name it in `scan.toml` beside Kyubi's configuration:

```toml
package = "native-clamav-scan"
version = "0.1.0"
digest = "<the installed package's digest>"
[settings]
clamd_port = "3310"
```

clamd must listen on loopback TCP (`TCPSocket 3310`, `TCPAddr 127.0.0.1` in clamd.conf).
