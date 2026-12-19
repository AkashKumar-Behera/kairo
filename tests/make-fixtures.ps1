# Makes the spoken test clips (16 kHz mono WAV) with Windows' built-in speech voice. Output: tests/fixtures/*.wav
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Speech
$out = Join-Path $PSScriptRoot 'fixtures'
New-Item -ItemType Directory -Force $out | Out-Null
$clips = @{
  'open_notepad'       = 'Open Notepad.'
  'open_chrome_search' = 'Open Chrome and search for cats.'
  'question'           = 'What is two plus two? Answer in one word.'
  'notepad_kholo'      = 'Notepad kholo.'
  'hinglish_two'       = 'Chrome kholo, aur volume thoda kam karo.'
  'kairo_stop'         = 'Kairo stop.'
  'silence'            = ' '
}
foreach ($name in $clips.Keys) {
  $t = New-Object System.Speech.Synthesis.SpeechSynthesizer
  $fmt = New-Object System.Speech.AudioFormat.SpeechAudioFormatInfo(16000, [System.Speech.AudioFormat.AudioBitsPerSample]::Sixteen, [System.Speech.AudioFormat.AudioChannel]::Mono)
  $t.SetOutputToWaveFile((Join-Path $out "$name.wav"), $fmt)
  $t.Speak($clips[$name])
  $t.Dispose()
  Write-Output "$name.wav"
}
