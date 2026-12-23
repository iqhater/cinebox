Option Explicit

Dim fso, shell, scriptDir, psScript, command, exitCode, logPath

Set fso = CreateObject("Scripting.FileSystemObject")
Set shell = CreateObject("WScript.Shell")

scriptDir = fso.GetParentFolderName(WScript.ScriptFullName)
psScript = scriptDir & "\start-cinebox.ps1"
logPath = shell.ExpandEnvironmentStrings("%LOCALAPPDATA%\Cinebox\launcher.log")

If Not fso.FileExists(psScript) Then
    MsgBox "Launcher script not found: " & psScript, vbCritical, "Cinebox"
    WScript.Quit 1
End If

shell.CurrentDirectory = scriptDir
command = "powershell.exe -NoLogo -NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File """ & psScript & """"

' Wait for the launcher so startup failures can be reported and cleanup finishes.
exitCode = shell.Run(command, 0, True)

If exitCode <> 0 Then
    MsgBox "Cinebox launcher exited with code " & exitCode & "." & vbCrLf & _
           "See log: " & logPath, vbExclamation, "Cinebox"
End If

WScript.Quit exitCode
