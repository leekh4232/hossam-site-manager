// 관리 창의 시작점(hsm/gui.py 의 main). 트레이는 hsm 에 있으므로 창을 닫으면 프로세스가 끝남
//
// 실행 인자(PORTING.md 「창 실행 인자」)
//   없음            창을 엶
//   --tray          옛 트레이 자동 시작 등록이 부름. 창 없이 hsm manager start 만 하고 끝냄
//   --stay          앱 폴더를 옮기지 못한 보조 스크립트가 부름. 옮기기를 다시 하지 않고 창을 엶
//   --check-update  트레이 「업데이트 확인」이 부름. 창을 열고 바로 직접 확인함
// 이미 떠 있으면 그 창에 open 또는 check-update 를 보내고 끝냄. hsm 은 quit 을 보내 창을 닫게 함
#include "backend.h"
#include "gui.h"
#include "single.h"
#include "theme.h"

#include <QApplication>
#include <QCryptographicHash>
#include <QDir>
#include <QIcon>
#include <QMessageBox>
#include <QTimer>
#include <QTranslator>

#include <cstdio>
#include <cstdlib>

int main(int argc, char *argv[]) {
    QApplication app(argc, argv);
    QStringList args = app.arguments().mid(1);
    if (args.contains("--tray")) {
        try {
            Backend::startUp();
            return 0;
        } catch (const std::exception &e) {
            std::fprintf(stderr, "%s\n", e.what());
            return 1;
        }
    }
    // 잠금과 창 이름이 데이터 폴더를 따르므로 먼저 옮김
    if (Backend::settle(args.contains("--stay")))
        return 0;
    bool checkUpdate = args.contains("--check-update");
    // 이미 떠 있으면 그 창을 앞으로 가져오고 끝냄
    // 잠금 파일로 막으므로 앱이 바빠 소켓 연결이 늦어도 둘째 실행이 뚫리지 않음
    QString data = Backend::dataDir();
    // hsm 이 트레이에서 이 창에 말을 보낼 때 쓰는 이름(rust/hsm/src/single.rs)과 같아야 하므로 Windows 는 역슬래시로 바꿔 계산함
    QString name = "hsm-" + QCryptographicHash::hash(QDir::toNativeSeparators(data).toUtf8(), QCryptographicHash::Sha256).toHex().left(12);
    app.setApplicationName(TITLE);
    QString problem;
    std::unique_ptr<Instance> instance = acquire(name, checkUpdate ? "check-update" : "open", data, &problem);
    if (!instance) {
        if (problem.isEmpty())
            return 0;
        const QString text = QStringLiteral("데이터 폴더에 쓸 수 없어 열지 못했습니다.\n\n폴더: %1\n까닭: %2\n\n폴더의 권한과 디스크의 남은 자리를 확인한 뒤 다시 열어 주세요.")
                                 .arg(QDir::toNativeSeparators(data), problem);
        std::fprintf(stderr, "%s\n", qUtf8Printable(text));
        QMessageBox::critical(nullptr, TITLE, text);
        return 1;
    }
#ifndef Q_OS_MACOS
    // 맥은 묶음의 icon.icns 가 Dock 에 쓰이므로 512px 그림을 읽어 메모리에 두지 않음
    app.setWindowIcon(QIcon(":/icon.png"));
#endif
    QTranslator ko;  // 확인 창의 Yes·No 를 한글로 보임
    if (ko.load(":/qtbase_ko.qm"))
        app.installTranslator(&ko);
    theme::apply(app);
    Window window;
    instance->onMessage([&window](const QByteArray &m) {
        if (m == "open")
            window.open();
        else if (m == "check-update")
            window.checkFromTray();
        else if (m == "quit")  // 트레이 「앱 종료 (사이트는 계속 열림)」
            QApplication::quit();
    });
    window.show();
    // 트레이 「앱 종료」로 내려간 트레이 아이콘을 다시 띄움. 답이 없어도 창은 그대로 씀
    inBackground(&window, [] { Backend::trayShow(); }, [] {}, [](const QString &) {});
    if (checkUpdate)
        QTimer::singleShot(0, &window, [&window] { window.checkFromTray(); });
    int code = app.exec();
    // 뒤에서 관리자를 기다리던 일(최대 몇 분)이 끝나길 기다리지 않고 바로 끝냄. 띄운 hsm 은 그대로 돎
    instance.reset();
    std::fflush(nullptr);
    std::_Exit(code);
}
