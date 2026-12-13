@echo off
REM drafftink-sharing Windows 启动脚本
REM 先设置 env 文件中的环境变量，再启动服务端。示例：
REM   set SHARING_L3_KEY_B64=<32 bytes base64>
REM   item-api.exe

if "%SHARING_L3_KEY_B64%"=="" (
  echo [ERROR] 缺少 SHARING_L3_KEY_B64（32 字节 base64），服务端拒绝启动。
  exit /b 1
)
"%~dp0item-api.exe"
