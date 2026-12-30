; Codex Minibar NSIS installer template. Placeholders are filled by build.ps1.

Unicode true
ManifestDPIAware true

!include "MUI2.nsh"
!include "x64.nsh"
!include "LogicLib.nsh"

Name "{{PRODUCT_NAME}}"
BrandingText "{{PRODUCT_NAME}} {{VERSION}}"
OutFile "{{OUT_FILE}}"
InstallDir "{{INSTALL_DIR}}"
RequestExecutionLevel user
SetCompressor /SOLID lzma

VIProductVersion "{{VERSION}}.0"
VIAddVersionKey "ProductName" "{{PRODUCT_NAME}}"
VIAddVersionKey "CompanyName" "{{PUBLISHER}}"
VIAddVersionKey "FileDescription" "{{PRODUCT_NAME}} Setup ({{ARCH}})"
VIAddVersionKey "FileVersion" "{{VERSION}}"
VIAddVersionKey "ProductVersion" "{{VERSION}}"
VIAddVersionKey "LegalCopyright" "Copyright (C) {{PUBLISHER}}"

!define MUI_ABORTWARNING
!define MUI_ICON "{{ICON_FILE}}"
!define MUI_UNICON "{{ICON_FILE}}"

!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES

; Finish page: both checkboxes checked by default (do not set *_NOTCHECKED).
; Custom leave runs BEFORE MUI launches the app so the Run key exists first.
; The app then reconciles start_at_login from that key (NSIS must not rewrite
; UTF-8 settings.toml — Unicode FileWrite would corrupt it).
!define MUI_FINISHPAGE_RUN "$INSTDIR\codex-minibar.exe"
!define MUI_FINISHPAGE_RUN_TEXT "Launch Codex Minibar"
!define MUI_FINISHPAGE_SHOWREADME ""
!define MUI_FINISHPAGE_SHOWREADME_TEXT "Add to Startup"
!define MUI_FINISHPAGE_SHOWREADME_FUNCTION StartupCheckboxNoop
!define MUI_PAGE_CUSTOMFUNCTION_LEAVE FinishLeave
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

!macro RequireClosed
  ; Never terminate another installation or a portable copy by process name.
  IfFileExists "$INSTDIR\codex-minibar.exe" 0 done
  retry:
  System::Call 'kernel32::CreateFileW(w "$INSTDIR\codex-minibar.exe", i 0x40000000, i 0, p 0, i 3, i 0, p 0) p.r0'
  ${If} $0 == -1
    MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "Close Codex Minibar and check write access to $INSTDIR before continuing." /SD IDCANCEL IDRETRY retry
    Abort
  ${EndIf}
  System::Call 'kernel32::CloseHandle(p r0)'
  done:
!macroend

Function StartupCheckboxNoop
FunctionEnd

Function FinishLeave
  ${NSD_GetState} $mui.FinishPage.ShowReadme $0
  ${If} $0 == ${BST_CHECKED}
    WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Run" \
      "Codex Minibar" '"$INSTDIR\codex-minibar.exe"'
  ${Else}
    DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "Codex Minibar"
  ${EndIf}
FunctionEnd

Section "Install"
  ; A prior installation in this exact directory can be upgraded in place.
  FindFirst $0 $1 "$INSTDIR\*"
  ${DoWhile} $1 != ""
    ${If} $1 != "."
    ${AndIf} $1 != ".."
      ${ExitDo}
    ${EndIf}
    FindNext $0 $1
  ${Loop}
  FindClose $0
  StrCmp $1 "" ready
  ReadRegStr $0 SHCTX "Software\Microsoft\Windows\CurrentVersion\Uninstall\{{PRODUCT_NAME}} {{ARCH}}" "InstallLocation"
  ${If} $0 != $INSTDIR
  ${OrIfNot} ${FileExists} "$INSTDIR\Uninstall.exe"
    MessageBox MB_ICONSTOP|MB_OK "Select an empty directory or the existing Codex Minibar installation." /SD IDOK
    Abort
  ${EndIf}
  ready:
  !insertmacro RequireClosed
  SetOutPath "$INSTDIR"
  File /r "{{SOURCE_DIR}}\*.*"

  CreateDirectory "$SMPROGRAMS\{{PRODUCT_NAME}}"
  CreateShortCut "$SMPROGRAMS\{{PRODUCT_NAME}}\{{PRODUCT_NAME}}.lnk" "$INSTDIR\codex-minibar.exe"
  CreateShortCut "$DESKTOP\{{PRODUCT_NAME}}.lnk" "$INSTDIR\codex-minibar.exe"

  ; Make both executable names discoverable by ShellExecute/Win+R without
  ; adding the per-user install directory to PATH.
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\App Paths\codex-minibar.exe" "" "$INSTDIR\codex-minibar.exe"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\App Paths\codex-minibar.exe" "Path" "$INSTDIR"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\App Paths\minibar.exe" "" "$INSTDIR\codex-minibar.exe"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\App Paths\minibar.exe" "Path" "$INSTDIR"

  WriteUninstaller "$INSTDIR\Uninstall.exe"

  WriteRegStr SHCTX "Software\Microsoft\Windows\CurrentVersion\Uninstall\{{PRODUCT_NAME}} {{ARCH}}" \
    "DisplayName" "{{PRODUCT_NAME}} ({{ARCH}})"
  WriteRegStr SHCTX "Software\Microsoft\Windows\CurrentVersion\Uninstall\{{PRODUCT_NAME}} {{ARCH}}" \
    "DisplayVersion" "{{VERSION}}"
  WriteRegStr SHCTX "Software\Microsoft\Windows\CurrentVersion\Uninstall\{{PRODUCT_NAME}} {{ARCH}}" \
    "Publisher" "{{PUBLISHER}}"
  WriteRegStr SHCTX "Software\Microsoft\Windows\CurrentVersion\Uninstall\{{PRODUCT_NAME}} {{ARCH}}" \
    "DisplayIcon" "$INSTDIR\codex-minibar.exe"
  WriteRegStr SHCTX "Software\Microsoft\Windows\CurrentVersion\Uninstall\{{PRODUCT_NAME}} {{ARCH}}" \
    "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegStr SHCTX "Software\Microsoft\Windows\CurrentVersion\Uninstall\{{PRODUCT_NAME}} {{ARCH}}" \
    "InstallLocation" "$INSTDIR"
  WriteRegDWORD SHCTX "Software\Microsoft\Windows\CurrentVersion\Uninstall\{{PRODUCT_NAME}} {{ARCH}}" \
    "NoModify" 1
  WriteRegDWORD SHCTX "Software\Microsoft\Windows\CurrentVersion\Uninstall\{{PRODUCT_NAME}} {{ARCH}}" \
    "NoRepair" 1
SectionEnd

Section "Uninstall"
  !insertmacro RequireClosed
  Delete "$DESKTOP\{{PRODUCT_NAME}}.lnk"
  Delete "$SMPROGRAMS\{{PRODUCT_NAME}}\{{PRODUCT_NAME}}.lnk"
  RMDir "$SMPROGRAMS\{{PRODUCT_NAME}}"

  DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\App Paths\codex-minibar.exe"
  DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\App Paths\minibar.exe"

  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "Codex Minibar"
  DeleteRegKey SHCTX "Software\Microsoft\Windows\CurrentVersion\Uninstall\{{PRODUCT_NAME}} {{ARCH}}"

{{UNINSTALL_FILES}}
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"
SectionEnd
