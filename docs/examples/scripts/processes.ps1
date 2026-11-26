# A script widget: how many processes are running. See docs/SCRIPTS.md.
$count = (Get-Process).Count
@{ text = "$count"; icon = 'E9D9'; tooltip = 'processes' } | ConvertTo-Json -Compress
