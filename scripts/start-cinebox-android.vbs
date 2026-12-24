Option Explicit

Dim fso, shell, scriptDir, psScript, command, exitCode, logPath

Set fso = CreateObject("Scripting.FileSystemObject")
Set shell = CreateObject("WScript.Shell")

scriptDir = fso.GetParentFolderName(WScript.ScriptFullName)
psScript = scriptDir & "\start-cinebox-android.ps1"
logPath = shell.ExpandEnvironmentStrings("%LOCALAPPDATA%\Cinebox\android-launcher.log")

If Not fso.FileExists(psScript) Then
    MsgBox "Android launcher script not found: " & psScript, vbCritical, "Cinebox"
    WScript.Quit 1
End If

shell.CurrentDirectory = scriptDir
command = "powershell.exe -NoLogo -NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File """ & psScript & """"

' Wait for the build and deploy so failures can be reported.
exitCode = shell.Run(command, 0, True)

If exitCode <> 0 Then
    MsgBox "Cinebox Android launcher exited with code " & exitCode & "." & vbCrLf & _
           "See log: " & logPath, vbExclamation, "Cinebox"
End If

WScript.Quit exitCode
