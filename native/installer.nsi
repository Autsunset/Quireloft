Unicode true
Name "Quireloft"
OutFile "${INSTALLER}"
InstallDir "$LOCALAPPDATA\Programs\Quireloft"
InstallDirRegKey HKCU "Software\Quireloft\Native" "InstallDir"
RequestExecutionLevel user
SetCompressor /SOLID lzma

!include "MUI2.nsh"
!include "LogicLib.nsh"
!include "FileFunc.nsh"
!include "Sections.nsh"
!include "nsDialogs.nsh"
!include "x64.nsh"
!define MUI_ICON "${ICON}"
!define MUI_UNICON "${ICON}"
!include "consent.nsh"

!define NATIVE_KEY "Software\Quireloft\Native"
!define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\QuireloftNative"
!define LEGACY_UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\Quireloft"
!define PROGID "Quireloft.Native.Document"
!define CLASSES "Software\Classes"

Var NativeDir
Var NativeVersion
Var LegacyDir
Var LegacyVersion

!insertmacro MUI_PAGE_LICENSE "${PAYLOAD}${PATH_SEP}LICENSE.txt"
Page custom PreviousVersionPage
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "SimpChinese"
!insertmacro MUI_LANGUAGE "TradChinese"

LangString AssociationsTitle ${LANG_ENGLISH} "Add Quireloft to Open with"
LangString AssociationsTitle ${LANG_SIMPCHINESE} "文件关联（添加到「打开方式」）"
LangString AssociationsTitle ${LANG_TRADCHINESE} "檔案關聯（加入「開啟方式」）"
LangString AssociationsDescription ${LANG_ENGLISH} "Add Quireloft to Open with for supported files and keep your current default apps."
LangString AssociationsDescription ${LANG_SIMPCHINESE} "在支持格式的「打开方式」中添加页间，保留现有默认应用。"
LangString AssociationsDescription ${LANG_TRADCHINESE} "將頁間加入支援格式的「開啟方式」，保留現有預設應用程式。"
LangString PreviousHeader ${LANG_ENGLISH} "Existing installations"
LangString PreviousHeader ${LANG_SIMPCHINESE} "检测到已安装的版本"
LangString PreviousHeader ${LANG_TRADCHINESE} "偵測到已安裝的版本"
LangString PreviousSummary ${LANG_ENGLISH} "Setup will remove these versions before installing. Your files and workspace will be kept."
LangString PreviousSummary ${LANG_SIMPCHINESE} "安装时会先卸载下列版本，并保留你的文档和本地工作区。"
LangString PreviousSummary ${LANG_TRADCHINESE} "安裝時會先解除安裝下列版本，並保留你的文件與本機工作區。"
LangString AppInUse ${LANG_ENGLISH} "Close Quireloft and try again. This copy is currently in use: $0"
LangString AppInUse ${LANG_SIMPCHINESE} "请关闭页间后重试。以下程序正在使用中：$0"
LangString AppInUse ${LANG_TRADCHINESE} "請關閉頁間後再試。下列程式正在使用中：$0"
LangString UninstallFailed ${LANG_ENGLISH} "Setup could not remove the previous version from $1."
LangString UninstallFailed ${LANG_SIMPCHINESE} "无法卸载 $1 中的旧版页间。"
LangString UninstallFailed ${LANG_TRADCHINESE} "無法解除安裝 $1 中的舊版頁間。"
LangString InstallFailed ${LANG_ENGLISH} "Setup could not write to $INSTDIR."
LangString InstallFailed ${LANG_SIMPCHINESE} "无法写入安装目录 $INSTDIR。"
LangString InstallFailed ${LANG_TRADCHINESE} "無法寫入安裝目錄 $INSTDIR。"

!macro QuireloftAssociations ACTION
  !insertmacro ${ACTION} ".pdf"
  !insertmacro ${ACTION} ".ofd"
  !insertmacro ${ACTION} ".xps"
  !insertmacro ${ACTION} ".oxps"
  !insertmacro ${ACTION} ".txt"
  !insertmacro ${ACTION} ".md"
  !insertmacro ${ACTION} ".markdown"
  !insertmacro ${ACTION} ".tex"
  !insertmacro ${ACTION} ".json"
  !insertmacro ${ACTION} ".csv"
  !insertmacro ${ACTION} ".tsv"
  !insertmacro ${ACTION} ".tab"
  !insertmacro ${ACTION} ".docx"
  !insertmacro ${ACTION} ".docm"
  !insertmacro ${ACTION} ".dotx"
  !insertmacro ${ACTION} ".dotm"
  !insertmacro ${ACTION} ".doc"
  !insertmacro ${ACTION} ".dot"
  !insertmacro ${ACTION} ".rtf"
  !insertmacro ${ACTION} ".wps"
  !insertmacro ${ACTION} ".wpt"
  !insertmacro ${ACTION} ".xlsx"
  !insertmacro ${ACTION} ".xlsm"
  !insertmacro ${ACTION} ".xltx"
  !insertmacro ${ACTION} ".xltm"
  !insertmacro ${ACTION} ".xlam"
  !insertmacro ${ACTION} ".xls"
  !insertmacro ${ACTION} ".xlt"
  !insertmacro ${ACTION} ".xla"
  !insertmacro ${ACTION} ".xlsb"
  !insertmacro ${ACTION} ".et"
  !insertmacro ${ACTION} ".ett"
  !insertmacro ${ACTION} ".pptx"
  !insertmacro ${ACTION} ".pptm"
  !insertmacro ${ACTION} ".potx"
  !insertmacro ${ACTION} ".potm"
  !insertmacro ${ACTION} ".ppsx"
  !insertmacro ${ACTION} ".ppsm"
  !insertmacro ${ACTION} ".ppt"
  !insertmacro ${ACTION} ".pot"
  !insertmacro ${ACTION} ".pps"
  !insertmacro ${ACTION} ".dps"
  !insertmacro ${ACTION} ".dpt"
  !insertmacro ${ACTION} ".odt"
  !insertmacro ${ACTION} ".ott"
  !insertmacro ${ACTION} ".odm"
  !insertmacro ${ACTION} ".ods"
  !insertmacro ${ACTION} ".ots"
  !insertmacro ${ACTION} ".odp"
  !insertmacro ${ACTION} ".otp"
  !insertmacro ${ACTION} ".odg"
  !insertmacro ${ACTION} ".otg"
  !insertmacro ${ACTION} ".odf"
  !insertmacro ${ACTION} ".fodt"
  !insertmacro ${ACTION} ".fodp"
  !insertmacro ${ACTION} ".fodg"
  !insertmacro ${ACTION} ".fods"
  !insertmacro ${ACTION} ".vsdx"
  !insertmacro ${ACTION} ".vsdm"
  !insertmacro ${ACTION} ".vstx"
  !insertmacro ${ACTION} ".vstm"
  !insertmacro ${ACTION} ".epub"
  !insertmacro ${ACTION} ".pages"
  !insertmacro ${ACTION} ".numbers"
  !insertmacro ${ACTION} ".key"
  !insertmacro ${ACTION} ".tif"
  !insertmacro ${ACTION} ".tiff"
  !insertmacro ${ACTION} ".btf"
  !insertmacro ${ACTION} ".tf2"
  !insertmacro ${ACTION} ".tf8"
  !insertmacro ${ACTION} ".png"
  !insertmacro ${ACTION} ".jpg"
  !insertmacro ${ACTION} ".jpeg"
  !insertmacro ${ACTION} ".jpe"
  !insertmacro ${ACTION} ".jfif"
  !insertmacro ${ACTION} ".gif"
  !insertmacro ${ACTION} ".webp"
  !insertmacro ${ACTION} ".bmp"
  !insertmacro ${ACTION} ".ico"
  !insertmacro ${ACTION} ".svg"
  !insertmacro ${ACTION} ".mmd"
  !insertmacro ${ACTION} ".mermaid"
  !insertmacro ${ACTION} ".dwg"
  !insertmacro ${ACTION} ".dxf"
!macroend

!macro AddOpenWith EXT
  WriteRegStr HKCU "${CLASSES}\${EXT}\OpenWithProgids" "${PROGID}" ""
  WriteRegStr HKCU "${CLASSES}\Applications\quireloft-native.exe\SupportedTypes" "${EXT}" ""
!macroend

!macro RemoveOpenWith EXT
  DeleteRegValue HKCU "${CLASSES}\${EXT}\OpenWithProgids" "${PROGID}"
  DeleteRegKey /ifempty HKCU "${CLASSES}\${EXT}\OpenWithProgids"
  DeleteRegKey /ifempty HKCU "${CLASSES}\${EXT}"
!macroend

!macro ReadInstall KEY DIR VERSION
  ReadRegStr ${DIR} HKCU "${KEY}" "InstallLocation"
  StrCpy $0 ${DIR} 1
  ${If} $0 == '"'
    StrCpy ${DIR} ${DIR} -1 1
  ${EndIf}
  ${If} ${DIR} != ""
    GetFullPathName ${DIR} ${DIR}
    ReadRegStr $0 HKCU "${KEY}" "UninstallString"
    ${If} $0 == '"${DIR}\uninstall.exe"'
      ReadRegStr ${VERSION} HKCU "${KEY}" "DisplayVersion"
    ${Else}
      StrCpy ${DIR} ""
    ${EndIf}
  ${EndIf}
!macroend

!macro CheckClosed DIR APP
  ${If} ${DIR} != ""
  ${AndIf} ${FileExists} "${DIR}\${APP}"
    ClearErrors
    FileOpen $0 "${DIR}\${APP}" a
    ${If} ${Errors}
      StrCpy $0 "${DIR}\${APP}"
      MessageBox MB_ICONSTOP "$(AppInUse)" /SD IDOK
      SetErrorLevel 1603
      Abort
    ${EndIf}
    FileClose $0
  ${EndIf}
!macroend

!macro RemoveInstall DIR APP KEY
  ${If} ${DIR} != ""
    StrCpy $1 ${DIR}
    ${If} ${FileExists} "$1\uninstall.exe"
      ClearErrors
      ExecWait '"$1\uninstall.exe" /S _?=$1' $2
      ${If} ${Errors}
      ${OrIf} $2 != 0
        MessageBox MB_ICONSTOP "$(UninstallFailed)" /SD IDOK
        SetErrorLevel 1603
        Abort
      ${EndIf}
    ${EndIf}
    ${If} ${FileExists} "$1\${APP}"
      MessageBox MB_ICONSTOP "$(UninstallFailed)" /SD IDOK
      SetErrorLevel 1603
      Abort
    ${EndIf}
    Delete "$1\uninstall.exe"
    RMDir "$1"
    DeleteRegKey HKCU "${KEY}"
  ${EndIf}
!macroend

Function PreviousVersionPage
  ${If} $NativeDir == ""
  ${AndIf} $LegacyDir == ""
    Abort
  ${EndIf}
  !insertmacro MUI_HEADER_TEXT "$(PreviousHeader)" "$(PreviousSummary)"
  nsDialogs::Create 1018
  Pop $0
  ${If} $0 == error
    Abort
  ${EndIf}
  ${If} $NativeDir != ""
    ${NSD_CreateLabel} 0 8u 100% 35u "Quireloft Native $NativeVersion$\r$\n$NativeDir"
    Pop $0
  ${EndIf}
  ${If} $LegacyDir != ""
    ${NSD_CreateLabel} 0 53u 100% 35u "Quireloft $LegacyVersion$\r$\n$LegacyDir"
    Pop $0
  ${EndIf}
  nsDialogs::Show
FunctionEnd

Function un.onInit
  !insertmacro SelectSystemLanguage
  SetShellVarContext current
FunctionEnd

Section "Quireloft" CORE
  SectionIn RO
  ClearErrors
  CreateDirectory "$INSTDIR"
  GetTempFileName $0 "$INSTDIR"
  ${If} ${Errors}
    MessageBox MB_ICONSTOP "$(InstallFailed)" /SD IDOK
    SetErrorLevel 1603
    Abort
  ${EndIf}
  Delete "$0"

  !insertmacro CheckClosed $NativeDir "quireloft-native.exe"
  !insertmacro CheckClosed $LegacyDir "quireloft.exe"
  SetOutPath "$TEMP"
  !insertmacro RemoveInstall $NativeDir "quireloft-native.exe" "${UNINSTALL_KEY}"
  !insertmacro RemoveInstall $LegacyDir "quireloft.exe" "${LEGACY_UNINSTALL_KEY}"

  ClearErrors
  SetOutPath "$INSTDIR"
  File "${PAYLOAD}${PATH_SEP}quireloft-native.exe"
  File "${PAYLOAD}${PATH_SEP}LICENSE.txt"
  File "${PAYLOAD}${PATH_SEP}THIRD-PARTY-NOTICES.txt"
  File "${PAYLOAD}${PATH_SEP}README.txt"
  File "${PAYLOAD}${PATH_SEP}Measure-QuireloftMemory.ps1"
  FileOpen $0 "$INSTDIR\.quireloft-delivery" w
  FileWrite $0 "windows-installer$\r$\n"
  FileClose $0
  WriteUninstaller "$INSTDIR\uninstall.exe"
  ${If} ${Errors}
    MessageBox MB_ICONSTOP "$(InstallFailed)" /SD IDOK
    SetErrorLevel 1603
    Abort
  ${EndIf}
  CreateShortCut "$SMPROGRAMS\Quireloft Native.lnk" "$INSTDIR\quireloft-native.exe"
  WriteRegStr HKCU "${NATIVE_KEY}" "InstallDir" "$INSTDIR"
  WriteRegDWORD HKCU "${NATIVE_KEY}" "FileAssociations" 0
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayName" "Quireloft"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayIcon" "$INSTDIR\quireloft-native.exe"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoRepair" 1
SectionEnd

Section /o "$(AssociationsTitle)" ASSOCIATIONS
  WriteRegDWORD HKCU "${NATIVE_KEY}" "FileAssociations" 1
  WriteRegStr HKCU "${CLASSES}\${PROGID}" "" "Quireloft document"
  WriteRegStr HKCU "${CLASSES}\${PROGID}\DefaultIcon" "" '"$INSTDIR\quireloft-native.exe",0'
  WriteRegStr HKCU "${CLASSES}\${PROGID}\shell\open\command" "" '"$INSTDIR\quireloft-native.exe" "%1"'
  WriteRegStr HKCU "${CLASSES}\Applications\quireloft-native.exe" "FriendlyAppName" "页间 · Quireloft"
  WriteRegStr HKCU "${CLASSES}\Applications\quireloft-native.exe\DefaultIcon" "" '"$INSTDIR\quireloft-native.exe",0'
  WriteRegStr HKCU "${CLASSES}\Applications\quireloft-native.exe\shell\open\command" "" '"$INSTDIR\quireloft-native.exe" "%1"'
  !insertmacro QuireloftAssociations AddOpenWith
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
SectionEnd

!insertmacro MUI_FUNCTION_DESCRIPTION_BEGIN
  !insertmacro MUI_DESCRIPTION_TEXT ${ASSOCIATIONS} "$(AssociationsDescription)"
!insertmacro MUI_FUNCTION_DESCRIPTION_END

Function .onInit
  !insertmacro SelectSystemLanguage
  ${IfNot} ${RunningX64}
    MessageBox MB_ICONSTOP "Quireloft requires Windows x64."
    Abort
  ${EndIf}
  SetShellVarContext current
  !insertmacro ReadInstall "${UNINSTALL_KEY}" $NativeDir $NativeVersion
  !insertmacro ReadInstall "${LEGACY_UNINSTALL_KEY}" $LegacyDir $LegacyVersion

  ClearErrors
  ReadRegDWORD $0 HKCU "${NATIVE_KEY}" "FileAssociations"
  ${If} ${Errors}
    ReadRegStr $0 HKCU "${CLASSES}\${PROGID}\shell\open\command" ""
    ${If} $NativeDir != ""
    ${AndIf} $0 == '"$NativeDir\quireloft-native.exe" "%1"'
      !insertmacro SelectSection ${ASSOCIATIONS}
    ${EndIf}
  ${ElseIf} $0 == 1
    !insertmacro SelectSection ${ASSOCIATIONS}
  ${EndIf}
  ${If} ${Silent}
    ${GetParameters} $0
    ClearErrors
    ${GetOptions} $0 "/ASSOCIATE=" $1
    ${IfNot} ${Errors}
      ${If} $1 == 1
        !insertmacro SelectSection ${ASSOCIATIONS}
      ${ElseIf} $1 == 0
        !insertmacro UnselectSection ${ASSOCIATIONS}
      ${EndIf}
    ${EndIf}
  ${EndIf}
FunctionEnd

Section "Uninstall"
  !insertmacro CheckClosed $INSTDIR "quireloft-native.exe"
  !insertmacro QuireloftAssociations RemoveOpenWith
  DeleteRegKey HKCU "${CLASSES}\${PROGID}"
  DeleteRegKey HKCU "${CLASSES}\Applications\quireloft-native.exe"
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
  Delete "$SMPROGRAMS\Quireloft Native.lnk"
  Delete "$INSTDIR\quireloft-native.exe"
  Delete "$INSTDIR\LICENSE.txt"
  Delete "$INSTDIR\THIRD-PARTY-NOTICES.txt"
  Delete "$INSTDIR\README.txt"
  Delete "$INSTDIR\Measure-QuireloftMemory.ps1"
  Delete "$INSTDIR\.quireloft-delivery"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
  DeleteRegKey HKCU "${NATIVE_KEY}"
  DeleteRegKey HKCU "${UNINSTALL_KEY}"
SectionEnd
