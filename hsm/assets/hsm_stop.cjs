'use strict';
// Windows 에는 SIGTERM 이 없어, 관리자가 표준 입력을 닫으면 앱의 SIGTERM 처리기를 부름
// 환경 변수를 지워 앱이 fork 한 자식에서는 아무것도 하지 않게 함
if (process.env.HSM_STDIN_STOP === '1' && require('node:worker_threads').isMainThread) {
  delete process.env.HSM_STDIN_STOP;
  process.stdin.on('error', () => {});
  process.stdin.on('end', () => {
    if (process.listenerCount('SIGTERM') > 0) process.emit('SIGTERM', 'SIGTERM');
    else process.exit(0);
  });
  process.stdin.resume();
  process.stdin.unref?.();
}
