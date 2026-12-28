Unicode true
!include "MUI2.nsh"
!include "x64.nsh"
!include "WinVer.nsh"

!define UNINSTALL "Software\Microsoft\Windows\CurrentVersion\Uninstall\NerionX.QingKuang"
!define HOME "https://nerionx.com/"
Name "轻框截图"
Caption "轻框截图 · NerionX"
SetFont "Microsoft YaHei UI" 9
BrandingText "NerionX   ·   轻框截图   v${VERSION}"
OutFile "${OUTPUT}"
RequestExecutionLevel user
ManifestDPIAware true
InstallDir "$LOCALAPPDATA\Programs\NerionX\QingKuang"
SetCompressor /SOLID lzma
VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "轻框截图"
VIAddVersionKey "FileDescription" "轻框截图安装程序 · NerionX · Windows x64"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "CompanyName" "NerionX"
VIAddVersionKey "LegalCopyright" "© 2026 QingKuang contributors · MIT"

!define MUI_ICON "..\assets\qingkuang.ico"
!define MUI_UNICON "..\assets\qingkuang.ico"
!define MUI_WELCOMEFINISHPAGE_BITMAP "welcome.bmp"
!define MUI_WELCOMEPAGE_TITLE "安装轻框截图"
!define MUI_WELCOMEPAGE_TEXT "NerionX   ·   免费开源   ·   Windows x64$\r$\n$\r$\n按 Ctrl + Shift + A 框选屏幕，按 Enter 复制。也可以标注、贴图、长截图或录制选区。$\r$\n$\r$\n仅为当前用户安装，并添加开始菜单快捷方式。增强识别模型可在设置中按需下载。"
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_TITLE "轻框截图已安装"
!define MUI_FINISHPAGE_TEXT "启动后，单击系统托盘中的轻框图标即可截图。右键图标可更改快捷键，或打开「更多工具」查看轻屏护眼和轻启键。"
!define MUI_FINISHPAGE_RUN "$INSTDIR\QingKuang.exe"
!define MUI_FINISHPAGE_RUN_TEXT "启动轻框截图"
!define MUI_FINISHPAGE_LINK "NerionX   ${HOME}"
!define MUI_FINISHPAGE_LINK_LOCATION "${HOME}"
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "SimpChinese"

!macro EnsureClosed
  System::Call 'kernel32::OpenMutexW(i 0x100000, i 0, w "Local\QingKuang.Screenshot.V2") p.r0'
  StrCmp $0 0 done
  System::Call 'kernel32::CloseHandle(p r0)'
  MessageBox MB_ICONSTOP|MB_OK "轻框正在运行。请先在托盘右键选择「退出」，再重试。" /SD IDOK
  SetErrorLevel 2
  Abort
  done:
!macroend

Function .onInit
  ${IfNot} ${RunningX64}
  ${OrIfNot} ${AtLeastWin10}
    MessageBox MB_ICONSTOP|MB_OK "请使用 64 位 Windows 10 或更高版本。" /SD IDOK
    SetErrorLevel 3
    Abort
  ${EndIf}
  SetRegView 64
  !insertmacro EnsureClosed
FunctionEnd

Function un.onInit
  SetRegView 64
  !insertmacro EnsureClosed
FunctionEnd

Section
  SetShellVarContext current
  SetOutPath "$INSTDIR"
  File "${STAGE}\QingKuang.exe"
  File "${STAGE}\LICENSE"
  File "${STAGE}\NOTICES.txt"
  File "${STAGE}\使用说明.txt"
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  CreateShortcut "$SMPROGRAMS\轻框截图 · NerionX.lnk" "$INSTDIR\QingKuang.exe"
  WriteRegStr HKCU "${UNINSTALL}" "DisplayName" "轻框截图"
  WriteRegStr HKCU "${UNINSTALL}" "Publisher" "NerionX"
  WriteRegStr HKCU "${UNINSTALL}" "URLInfoAbout" "${HOME}"
  WriteRegStr HKCU "${UNINSTALL}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINSTALL}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL}" "DisplayIcon" "$INSTDIR\QingKuang.exe"
  WriteRegStr HKCU "${UNINSTALL}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegStr HKCU "${UNINSTALL}" "QuietUninstallString" '"$INSTDIR\Uninstall.exe" /S'
  WriteRegDWORD HKCU "${UNINSTALL}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTALL}" "NoRepair" 1
SectionEnd

Section "Uninstall"
  SetShellVarContext current
  Delete "$INSTDIR\QingKuang.exe"
  IfFileExists "$INSTDIR\QingKuang.exe" 0 +3
    SetErrorLevel 4
    Abort "请退出轻框后重新卸载。"
  Delete "$SMPROGRAMS\轻框截图 · NerionX.lnk"
  ReadRegStr $0 HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "QingKuangScreenshot"
  StrCmp $0 '"$INSTDIR\QingKuang.exe"' 0 +2
    DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "QingKuangScreenshot"
  DeleteRegKey HKCU "${UNINSTALL}"
  Delete "$INSTDIR\LICENSE"
  Delete "$INSTDIR\NOTICES.txt"
  Delete "$INSTDIR\使用说明.txt"
  Delete "$INSTDIR\Uninstall.exe"
  ; Leave personal settings, optional OCR models and unrelated files intact.
  RMDir "$INSTDIR"
SectionEnd
