"""hossam-site-manager 앱 런처: HSM_ENTRY(모듈:속성)를 불러와 waitress 로 띄움"""
import datetime
import importlib
import json
import os
import signal
import sys
import threading
import _thread


def log(level, msg, **extra):
    row = {"ts": datetime.datetime.now(datetime.timezone.utc).isoformat(), "level": level, "msg": msg, "source": "launcher"}
    row.update(extra)
    print(json.dumps(row, ensure_ascii=False), flush=True)


def load_app(entry):
    mod_name, _, attr = entry.partition(":")
    sys.path.insert(0, os.getcwd())
    obj = importlib.import_module(mod_name)
    for part in (attr or "app").split("."):
        obj = getattr(obj, part)
    return obj


def take_stop_pipe(sigbreak):
    """Windows: 관리자의 멈춤 요청 파이프(표준 입력)를 앱을 불러오기 전에 런처만 쓰게 떼어 둠

    앱에게는 표준 입력으로 os.devnull 을 줌. 앱이 sys.stdin 이나 fd 0 을 닫아도 이 파이프는 그대로라
    관리자가 닫은 때만 멈춤. os.dup 은 상속되지 않는 fd 를 돌려줘 앱의 자식 프로세스도 파이프를 잡지 않음
    """
    if sigbreak is None or os.environ.get("HSM_STDIN_STOP") != "1":
        return None
    fd = os.dup(0)
    null = os.open(os.devnull, os.O_RDONLY)
    os.dup2(null, 0)
    os.close(null)
    sys.stdin = open(0, "r", closefd=False)
    return fd


def main():
    entry = os.environ.get("HSM_ENTRY", "wsgi:app")
    sigbreak = getattr(signal, "SIGBREAK", None)
    stop_fd = take_stop_pipe(sigbreak)
    app = load_app(entry)
    # 앱이 import 때 등록한 SIGTERM 처리기. 종료 때 먼저 불러 진행 중인 일(git 커밋 등)을 마무리할 틈을 줌
    # Windows 는 SIGTERM 이 오지 않음. SIGTERM 처리기가 없고 SIGBREAK 처리기만 있으면 그것을 부름
    # 처리기에는 그 처리기의 신호 번호를 넘김(SIGTERM 처리기에는 SIGTERM)
    app_handler, app_signum = signal.getsignal(signal.SIGTERM), signal.SIGTERM
    if not callable(app_handler) and sigbreak is not None:
        app_handler, app_signum = signal.getsignal(sigbreak), sigbreak

    from waitress.server import create_server

    server = create_server(
        app,
        host=os.environ.get("HOST", "127.0.0.1"),
        port=int(os.environ["PORT"]),
        threads=int(os.environ.get("HSM_THREADS", "4")),
        trusted_proxy="127.0.0.1",
        trusted_proxy_count=1,
        trusted_proxy_headers={"x-forwarded-for", "x-forwarded-proto"},
        clear_untrusted_proxy_headers=True,
    )
    stopping = []

    def on_term(signum, frame):
        if stopping:
            return
        stopping.append(signum)
        log("info", "stopping", signal=signal.Signals(signum).name)
        if callable(app_handler):
            try:
                app_handler(app_signum, frame)
            except SystemExit:
                pass
            except Exception as e:  # 앱 처리기가 실패해도 서버는 닫음
                log("error", "app SIGTERM handler failed", error=repr(e))
        raise SystemExit(0)

    signal.signal(signal.SIGTERM, on_term)
    signal.signal(signal.SIGINT, on_term)
    if sigbreak is not None:
        signal.signal(sigbreak, on_term)
    if stop_fd is not None:
        # Windows 의 정상 종료 요청: 관리자가 파이프를 닫아 EOF 가 오면 주 스레드에 SIGBREAK 를 일으켜 위 처리기로 멈춤
        # 읽기 오류는 관리자의 요청이 아니므로 멈추지 않고 남김(관리자는 필요하면 강제 종료함)
        def watch_stop_pipe():
            try:
                while os.read(stop_fd, 4096):
                    pass
            except OSError as e:
                log("error", "stop pipe read failed", error=repr(e))
                return
            _thread.interrupt_main(sigbreak)

        threading.Thread(target=watch_stop_pipe, name="hsm-stop-pipe", daemon=True).start()
    log("info", "listening", entry=entry, port=int(os.environ["PORT"]), threads=int(os.environ.get("HSM_THREADS", "4")))
    try:
        server.run()
    except SystemExit:
        pass
    finally:
        server.close()
        # 처리 중인 요청이 끝날 때까지 잠깐 기다림. 관리자는 10초 뒤 강제 종료함
        server.task_dispatcher.shutdown(cancel_pending=True, timeout=5)
        log("info", "stopped")


if __name__ == "__main__":
    main()
