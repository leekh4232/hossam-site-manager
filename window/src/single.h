// 프로그램이 한 번만 실행되게 함(hsm/single.py 와 같음)
//
// - 실행 중인지는 잠금 파일로 판단함. 운영체제가 보장하는 잠금이라 거의 동시에 두 번 켜도 하나만 남음
// - 맥은 잠금과 소켓을 데이터 폴더에 둠. 임시 폴더에 두면 맥이 며칠 쓰지 않은 파일로 보고 지워, 켜 둔 채로도 막기가 풀림
//   데이터 폴더는 다른 맥으로 옮겨지기도 해, 파일 내용으로 판단하는 QLockFile 대신 프로세스와 함께 사라지는 flock 을 씀
// - 이미 실행 중이면 새로 켠 쪽은 사용자별 로컬 소켓으로 기존 프로그램에 알리고 끝남
#pragma once

#include <QObject>
#include <QString>
#include <functional>
#include <memory>

class QLocalServer;
class QLocalSocket;
class QLockFile;

QString defaultName(const QString &app);

// 실행 중인 프로그램에 message 를 보냄. 상대가 막 켜져 소켓을 열기 전이면 wait 초까지 다시 시도함
bool notify(const QString &name, const QByteArray &message, double wait = 3.0);

// 첫 실행이 쥐고 있는 자리. 프로그램이 끝날 때까지 살려 둠
class Instance : public QObject {
public:
    Instance(const QString &name, std::unique_ptr<QLockFile> qlock, int fd);
    ~Instance() override;
    void onMessage(std::function<void(const QByteArray &)> handler) { handler_ = std::move(handler); }

private:
    void accept();
    void read(QLocalSocket *sock);
    std::unique_ptr<QLockFile> qlock_;
    int fd_ = -1;
    QLocalServer *server_;
    std::function<void(const QByteArray &)> handler_;
};

// 첫 실행이면 Instance 를, 이미 실행 중이면 그쪽에 message 를 보내고 nullptr 를 돌려줌
// folder 는 데이터 폴더. 맥은 잠금과 소켓도 여기에 둠. 이 폴더에 쓸 수 없으면 nullptr 를 돌려주고 problem 에 까닭을 적음
std::unique_ptr<Instance> acquire(QString name, const QByteArray &message = "open", const QString &folder = QString(),
                                  QString *problem = nullptr);
