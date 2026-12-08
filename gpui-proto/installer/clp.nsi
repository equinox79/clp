; clp（GPUI 版）の Windows インストーラー。
; Tauri 版と同じ場所（%LOCALAPPDATA%\clp）・同じアンインストール情報（キー名 "clp"）に入れるので、
; Tauri 版の上に重ねて入れても、アプリ内の更新から入れても、そのまま置き換わる。データ（%APPDATA%\clp）には触れない。
;
; 作り方: makensis /DVERSION=0.2.0 /DEXE=path\to\clp.exe /DOUT=path\to\clp_0.2.0_x64-setup.exe clp.nsi
;
; 引数（Tauri 版の更新と同じ）:
;   /S       何も表示しない
;   /P       進み具合だけ表示する（確認の画面を出さない）
;   /UPDATE  更新として入れる
;   /R       入れ終わったら clp を起動する

Unicode true
ManifestDPIAware true
SetCompressor /SOLID lzma
RequestExecutionLevel user

!ifndef VERSION
  !error "VERSION を /DVERSION=x.y.z で渡してください"
!endif
!ifndef EXE
  !error "EXE を /DEXE=clp.exe のパスで渡してください"
!endif
!ifndef OUT
  !define OUT "clp_${VERSION}_x64-setup.exe"
!endif

!define NAME "clp"
!define UNINST_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\clp"
!define DIR_KEY "Software\clp\clp"
!define RUN_KEY "Software\Microsoft\Windows\CurrentVersion\Run"

Name "${NAME}"
OutFile "${OUT}"
InstallDir "$LOCALAPPDATA\clp"
InstallDirRegKey HKCU "${DIR_KEY}" ""
BrandingText "clp ${VERSION}"

VIProductVersion "${VERSION}.0"
VIAddVersionKey /LANG=0 "ProductName" "clp"
VIAddVersionKey /LANG=0 "FileDescription" "clp installer"
VIAddVersionKey /LANG=0 "FileVersion" "${VERSION}"
VIAddVersionKey /LANG=0 "ProductVersion" "${VERSION}"
VIAddVersionKey /LANG=0 "LegalCopyright" "clp"

!include "MUI2.nsh"
!include "FileFunc.nsh"
!include "LogicLib.nsh"

!define MUI_ICON "..\..\src-tauri\icons\icon.ico"
!define MUI_UNICON "..\..\src-tauri\icons\icon.ico"
!define MUI_ABORTWARNING

Var Passive
Var Restart

; 確認の画面は、/P（進み具合だけ）のときは飛ばす
!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipIfPassive
!insertmacro MUI_PAGE_WELCOME
!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipIfPassive
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipIfPassive
!define MUI_FINISHPAGE_RUN "$INSTDIR\clp.exe"
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "Japanese"

Function .onInit
  StrCpy $Passive 0
  StrCpy $Restart 0
  ${GetParameters} $0
  ClearErrors
  ${GetOptions} $0 "/P" $1
  ${IfNot} ${Errors}
    StrCpy $Passive 1
  ${EndIf}
  ClearErrors
  ${GetOptions} $0 "/R" $1
  ${IfNot} ${Errors}
    StrCpy $Restart 1
  ${EndIf}
  ${If} $Passive = 1
    SetAutoClose true
  ${EndIf}
FunctionEnd

Function SkipIfPassive
  ${If} $Passive = 1
    Abort
  ${EndIf}
FunctionEnd

; 動いている clp を止める（更新では呼び出し元が自分で終わるが、念のため待ってから止める）
!macro StopClp
  Sleep 500
  nsExec::Exec 'taskkill /F /IM clp.exe'
  Pop $0
  Sleep 300
!macroend

Section "clp" SecMain
  SetOutPath "$INSTDIR"
  !insertmacro StopClp
  ; 上書きできるまで少し待つ（止めた直後はファイルが掴まれていることがある）
  StrCpy $1 0
  retry:
  ClearErrors
  File "/oname=clp.exe" "${EXE}"
  ${If} ${Errors}
    IntOp $1 $1 + 1
    ${If} $1 < 20
      Sleep 250
      Goto retry
    ${EndIf}
    MessageBox MB_ICONSTOP "clp.exe を書き換えられませんでした。clp を終了してから、もう一度実行してください。"
    Abort
  ${EndIf}

  WriteUninstaller "$INSTDIR\uninstall.exe"
  CreateShortcut "$SMPROGRAMS\clp.lnk" "$INSTDIR\clp.exe"

  WriteRegStr HKCU "${DIR_KEY}" "" "$INSTDIR"
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayName" "clp"
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINST_KEY}" "Publisher" "clp"
  WriteRegStr HKCU "${UNINST_KEY}" "MainBinaryName" "clp.exe"
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayIcon" '"$INSTDIR\clp.exe"'
  WriteRegStr HKCU "${UNINST_KEY}" "InstallLocation" '"$INSTDIR"'
  WriteRegStr HKCU "${UNINST_KEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegDWORD HKCU "${UNINST_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINST_KEY}" "NoRepair" 1
  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  IntFmt $0 "0x%08X" $0
  WriteRegDWORD HKCU "${UNINST_KEY}" "EstimatedSize" "$0"

  ${If} $Restart = 1
    Exec '"$INSTDIR\clp.exe"'
  ${EndIf}
SectionEnd

Section "Uninstall"
  !insertmacro StopClp
  Delete "$INSTDIR\clp.exe"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\clp.lnk"
  DeleteRegValue HKCU "${RUN_KEY}" "clp"
  DeleteRegKey HKCU "${UNINST_KEY}"
  DeleteRegKey HKCU "${DIR_KEY}"
  DeleteRegKey /ifempty HKCU "Software\clp"
SectionEnd
